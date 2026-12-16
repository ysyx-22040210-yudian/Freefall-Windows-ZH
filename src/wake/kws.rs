//! Pure-Rust streaming Zipformer2 + Transducer open-vocabulary keyword spotter.
use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
};

use anyhow::{Context, Result, ensure};
use tract_onnx::{
    prelude::*,
    tract_core::ops::element_wise::{ElementWiseMiniOp, ElementWiseOp},
    tract_hir::{
        infer::Factoid,
        internal::{
            ElementWiseIntoHir, Expansion, InferenceResult, Solver, TensorProxy, check_input_arity,
            check_output_arity, expand,
        },
    },
};

use super::{
    bpe::{UnigramTokenizer, expand_phrase_variants},
    fbank::{KaldiFbank, NUM_MEL_BINS},
    model::ModelFiles,
};

const CHUNK_INPUT_FRAMES: usize = 45;
const CHUNK_STEP_FRAMES: usize = 32;
const BEAM_SIZE: usize = 4;
const DEFAULT_BOOST: f32 = 1.5;
const MAX_TRAILING_BLANKS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakePhase {
    Standby,
    Active,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeKind {
    Start,
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detection {
    pub kind: WakeKind,
    pub phrase: String,
    pub score: f32,
}

#[derive(Debug, Clone, Hash)]
struct CastToI64;

impl ElementWiseMiniOp for CastToI64 {
    fn name(&self) -> String {
        "CastToI64".into()
    }

    fn output_type(&self, _input_type: DatumType) -> Option<DatumType> {
        Some(DatumType::I64)
    }

    fn eval_out_of_place(&self, t: &Tensor, _out_dt: Option<DatumType>) -> TractResult<Tensor> {
        Ok(t.cast_to::<i64>()?.into_owned())
    }

    fn eval_in_place(&self, _t: &mut Tensor, _out_dt: Option<DatumType>) -> TractResult<()> {
        unreachable!("CastToI64 always runs out-of-place")
    }

    fn operating_datum_type(&self, dt: DatumType) -> DatumType {
        dt
    }
}

/// Replacement for tract-hir's `Range` expansion that computes output length
/// accurately for negative step sizes (used by Zipformer2 relative positions).
#[derive(Debug, Default, Clone, Hash)]
struct FixedRange;

impl Expansion for FixedRange {
    fn name(&self) -> Cow<'static, str> {
        "FixedRange".into()
    }

    fn rules<'r, 'p: 'r, 's: 'r>(
        &'s self,
        s: &mut Solver<'r>,
        inputs: &'p [TensorProxy],
        outputs: &'p [TensorProxy],
    ) -> InferenceResult {
        check_input_arity(inputs, 3)?;
        check_output_arity(outputs, 1)?;
        s.given_3(
            &inputs[0].datum_type,
            &inputs[1].datum_type,
            &inputs[2].datum_type,
            move |s, dt0, dt1, dt2| {
                let dt = DatumType::super_type_for([dt0, dt1, dt2]).context("No supertype")?;
                s.equals(dt, &outputs[0].datum_type)
            },
        )?;
        s.equals(&inputs[0].rank, 0)?;
        s.equals(&inputs[1].rank, 0)?;
        s.equals(&inputs[2].rank, 0)?;
        s.equals(&outputs[0].rank, 1)?;
        s.given_3(
            &inputs[0].value,
            &inputs[1].value,
            &inputs[2].value,
            move |s, v0, v1, v2| {
                let v0 = *v0.cast_to::<i64>()?.to_scalar::<i64>()?;
                let v1 = *v1.cast_to::<i64>()?.to_scalar::<i64>()?;
                let v2 = *v2.cast_to::<i64>()?.to_scalar::<i64>()?;
                let len = if v2 > 0 {
                    ((v1 - v0 + v2 - 1) / v2).max(0)
                } else if v2 < 0 {
                    ((v0 - v1 - v2 - 1) / (-v2)).max(0)
                } else {
                    0
                };
                s.equals(&outputs[0].shape[0], TDim::Val(len))
            },
        )?;
        Ok(())
    }

    fn wire(
        &self,
        prefix: &str,
        model: &mut TypedModel,
        inputs: &[OutletId],
    ) -> TractResult<TVec<OutletId>> {
        let dt = DatumType::super_type_for(
            inputs
                .iter()
                .map(|o| model.outlet_fact(*o).unwrap().datum_type),
        )
        .context("No supertype")?;
        let inputs = tract_onnx::tract_core::ops::cast::wire_cast(prefix, model, inputs, dt)?;
        let len = model.symbols.new_with_prefix("range");
        model.wire_node(
            prefix,
            tract_onnx::tract_core::ops::array::Range::new(len.into()),
            &inputs,
        )
    }
}

fn patch_zipformer_hir(model: &mut InferenceModel) {
    let range_nodes: Vec<usize> = model
        .nodes
        .iter()
        .filter(|n| format!("{:?}", n.op) == "Range")
        .map(|n| n.id)
        .collect();
    let cast_targets: Vec<usize> = model
        .nodes
        .iter()
        .filter(|n| format!("{:?}", n.op) == "Range" || n.name.contains("Clip"))
        .flat_map(|n| n.inputs.iter().map(|o| o.node))
        .collect();
    for nid in cast_targets {
        if format!("{:?}", model.nodes[nid].op).contains("Cast { to: TDim }") {
            model.nodes[nid].op =
                ElementWiseOp(Box::new(CastToI64), Some(DatumType::I64)).into_hir();
        }
    }
    for nid in range_nodes {
        model.nodes[nid].op = expand(FixedRange);
    }
}

#[derive(Clone, Debug)]
struct ContextState {
    next: HashMap<i32, usize>,
    fail: usize,
    output: Option<usize>,
    node_score: f32,
    threshold: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct ContextGraph {
    states: Vec<ContextState>,
    entries: Vec<(String, usize)>, // (display_phrase, token_len)
}

impl ContextGraph {
    pub(crate) fn build(
        phrases: &[String],
        tokenizer: &UnigramTokenizer,
        boost: f32,
        threshold: f32,
    ) -> Self {
        let mut states = vec![ContextState {
            next: HashMap::new(),
            fail: 0,
            output: None,
            node_score: 0.0,
            threshold: 0.0,
        }];
        let mut entries = Vec::new();

        for display_phrase in phrases {
            for variant in expand_phrase_variants(display_phrase) {
                let tokens = tokenizer.encode(&variant);
                if tokens.is_empty() {
                    continue;
                }
                let idx = entries.len();
                entries.push((display_phrase.clone(), tokens.len()));

                let mut cur = 0usize;
                for (depth, &tok) in tokens.iter().enumerate() {
                    let next_id = if let Some(&nid) = states[cur].next.get(&tok) {
                        nid
                    } else {
                        let nid = states.len();
                        states.push(ContextState {
                            next: HashMap::new(),
                            fail: 0,
                            output: None,
                            node_score: (depth + 1) as f32 * boost,
                            threshold,
                        });
                        states[cur].next.insert(tok, nid);
                        nid
                    };
                    cur = next_id;
                }
                states[cur].output = Some(idx);
                states[cur].threshold = threshold;
            }
        }

        // Build Aho-Corasick failure links via BFS.
        let mut queue = VecDeque::new();
        let root_children: Vec<usize> = states[0].next.values().copied().collect();
        for child in root_children {
            states[child].fail = 0;
            queue.push_back(child);
        }
        while let Some(u) = queue.pop_front() {
            let edges: Vec<(i32, usize)> = states[u].next.iter().map(|(&k, &v)| (k, v)).collect();
            for (tok, v) in edges {
                let mut f = states[u].fail;
                while f != 0 && !states[f].next.contains_key(&tok) {
                    f = states[f].fail;
                }
                let fail_target = *states[f].next.get(&tok).unwrap_or(&0);
                states[v].fail = fail_target;
                if states[v].output.is_none() {
                    states[v].output = states[fail_target].output;
                }
                queue.push_back(v);
            }
        }

        Self { states, entries }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn forward(&self, state: usize, token: i32) -> (f32, usize, Option<usize>) {
        let mut cur = state;
        while cur != 0 && !self.states[cur].next.contains_key(&token) {
            cur = self.states[cur].fail;
        }
        let next = *self.states[cur].next.get(&token).unwrap_or(&0);
        let delta = self.states[next].node_score - self.states[state].node_score;
        (delta, next, self.states[next].output)
    }
}

#[derive(Clone)]
struct Hypothesis {
    ys: Vec<i32>,
    log_prob: f32,
    ctx_state: usize,
    ac_score: f32,
    trailing_blanks: usize,
}

impl Hypothesis {
    fn initial() -> Self {
        Self {
            ys: vec![0, 0],
            log_prob: 0.0,
            ctx_state: 0,
            ac_score: 0.0,
            trailing_blanks: 0,
        }
    }
}

fn log_softmax(logits: &[f32]) -> Vec<f32> {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = logits.iter().map(|&x| (x - max).exp()).sum();
    let log_sum = max + sum.ln();
    logits.iter().map(|&x| x - log_sum).collect()
}

type RunnableModel = SimplePlan<TypedFact, Box<dyn TypedOp>, Graph<TypedFact, Box<dyn TypedOp>>>;

pub struct KeywordSpotter {
    encoder: RunnableModel,
    decoder: RunnableModel,
    joiner: RunnableModel,
    state_specs: Vec<(DatumType, Vec<usize>)>,
    states: Vec<std::sync::Arc<Tensor>>,
    dec_cache: HashMap<(i64, i64), std::sync::Arc<Tensor>>,
    fbank: KaldiFbank,
    start_graph: ContextGraph,
    stop_graph: ContextGraph,
    phase: WakePhase,
    hyps: Vec<Hypothesis>,
}

impl KeywordSpotter {
    pub fn load(
        files: &ModelFiles,
        start_phrases: &[String],
        stop_phrases: &[String],
        threshold: f32,
    ) -> Result<Self> {
        let tokenizer = UnigramTokenizer::from_file(&files.bpe_model)?;
        let start_graph = ContextGraph::build(start_phrases, &tokenizer, DEFAULT_BOOST, threshold);
        let stop_graph = ContextGraph::build(stop_phrases, &tokenizer, DEFAULT_BOOST, threshold);
        ensure!(
            !start_graph.is_empty(),
            "No valid wake start phrases could be tokenized"
        );

        let mut enc_model = tract_onnx::onnx()
            .model_for_path(&files.encoder)
            .with_context(|| format!("Loading {}", files.encoder.display()))?;
        let mut input_specs = Vec::with_capacity(enc_model.inputs.len());
        for i in 0..enc_model.inputs.len() {
            let fact = enc_model.input_fact(i)?.clone();
            let dt = fact
                .datum_type
                .concretize()
                .context("Encoder input missing concrete datum type")?;
            let shape: Vec<usize> = fact
                .shape
                .dims()
                .map(|d| {
                    d.concretize()
                        .and_then(|v| v.to_i64().ok())
                        .map(|v| v as usize)
                        .unwrap_or(1)
                })
                .collect();
            input_specs.push((dt, shape));
        }
        for (i, (dt, shape)) in input_specs.iter().enumerate() {
            enc_model.set_input_fact(i, InferenceFact::dt_shape(*dt, shape.as_slice()))?;
        }
        patch_zipformer_hir(&mut enc_model);
        let encoder = enc_model
            .into_optimized()
            .context("Optimizing KWS encoder")?
            .into_runnable()
            .context("Preparing KWS encoder")?;

        let mut dec_model = tract_onnx::onnx()
            .model_for_path(&files.decoder)
            .with_context(|| format!("Loading {}", files.decoder.display()))?
            .with_input_fact(0, InferenceFact::dt_shape(i64::datum_type(), [1usize, 2]))?;
        patch_zipformer_hir(&mut dec_model);
        let decoder = dec_model
            .into_optimized()
            .context("Optimizing KWS decoder")?
            .into_runnable()
            .context("Preparing KWS decoder")?;

        let joiner = tract_onnx::onnx()
            .model_for_path(&files.joiner)
            .with_context(|| format!("Loading {}", files.joiner.display()))?
            .with_input_fact(0, InferenceFact::dt_shape(f32::datum_type(), [1usize, 320]))?
            .with_input_fact(1, InferenceFact::dt_shape(f32::datum_type(), [1usize, 320]))?
            .into_optimized()
            .context("Optimizing KWS joiner")?
            .into_runnable()
            .context("Preparing KWS joiner")?;

        let state_specs: Vec<(DatumType, Vec<usize>)> = input_specs.into_iter().skip(1).collect();
        let states = zero_states(&state_specs)?;

        Ok(Self {
            encoder,
            decoder,
            joiner,
            state_specs,
            states,
            dec_cache: HashMap::new(),
            fbank: KaldiFbank::new(),
            start_graph,
            stop_graph,
            phase: WakePhase::Standby,
            hyps: vec![Hypothesis::initial()],
        })
    }

    pub fn set_phase(&mut self, phase: WakePhase) {
        if self.phase != phase {
            self.phase = phase;
            self.reset_beam();
        }
    }

    pub fn reset_beam(&mut self) {
        self.hyps = vec![Hypothesis::initial()];
    }

    pub fn reset_all(&mut self) -> Result<()> {
        self.fbank.reset();
        self.states = zero_states(&self.state_specs)?;
        self.reset_beam();
        Ok(())
    }

    /// Feed 16 kHz mono PCM samples in `[-1.0, 1.0]` and return the first
    /// keyword detection matching the current phase, if any.
    pub fn accept_samples(&mut self, samples: &[f32]) -> Result<Option<Detection>> {
        self.fbank.push_samples(samples);

        while self.fbank.frames.len() >= CHUNK_INPUT_FRAMES {
            let mut chunk = Vec::with_capacity(CHUNK_INPUT_FRAMES * NUM_MEL_BINS);
            for frame in self.fbank.frames.iter().take(CHUNK_INPUT_FRAMES) {
                chunk.extend_from_slice(frame);
            }
            for _ in 0..CHUNK_STEP_FRAMES {
                self.fbank.frames.pop_front();
            }

            // Skip inference if the active phase has no configured phrases.
            let active_empty = match self.phase {
                WakePhase::Standby => self.start_graph.is_empty(),
                WakePhase::Active => self.stop_graph.is_empty(),
            };
            if active_empty {
                continue;
            }

            let x = Tensor::from_shape(&[1, CHUNK_INPUT_FRAMES, NUM_MEL_BINS], &chunk)?;
            let mut inputs = tvec![x.into()];
            inputs.extend(self.states.iter().cloned().map(TValue::Const));
            let mut out = self.encoder.run(inputs)?;
            let enc_out = out.remove(0);
            self.states = out.into_iter().map(TValue::into_arc_tensor).collect();

            if let Some(det) = self.decode_encoder_output(&enc_out)? {
                // Reset decoding beam immediately so a single phrase never double-triggers.
                self.reset_beam();
                return Ok(Some(det));
            }
        }
        Ok(None)
    }

    fn decode_encoder_output(&mut self, enc_out: &TValue) -> Result<Option<Detection>> {
        let (kind, graph) = match self.phase {
            WakePhase::Standby => (WakeKind::Start, &self.start_graph),
            WakePhase::Active => (WakeKind::Stop, &self.stop_graph),
        };
        let view = enc_out.to_array_view::<f32>()?;
        let n_frames = view.shape()[1];
        let mut best_match: Option<Detection> = None;

        for t in 0..n_frames {
            let frame_view = view.slice(tract_ndarray::s![0, t, ..]);
            let frame_slice = frame_view
                .as_slice()
                .context("Non-contiguous encoder frame")?;
            let enc_frame = Tensor::from_shape(&[1, 320], frame_slice)?;
            let mut next_hyps: HashMap<Vec<i32>, Hypothesis> = HashMap::new();

            for hyp in &self.hyps {
                let y0 = i64::from(hyp.ys[hyp.ys.len() - 2]);
                let y1 = i64::from(hyp.ys[hyp.ys.len() - 1]);
                let dec_out = if let Some(cached) = self.dec_cache.get(&(y0, y1)) {
                    TValue::Const(cached.clone())
                } else {
                    if self.dec_cache.len() > 2048 {
                        self.dec_cache.clear();
                    }
                    let y = tract_ndarray::arr2(&[[y0, y1]]).into_tensor();
                    let d = self
                        .decoder
                        .run(tvec![y.into()])?
                        .remove(0)
                        .into_arc_tensor();
                    self.dec_cache.insert((y0, y1), d.clone());
                    TValue::Const(d)
                };
                let logit = self
                    .joiner
                    .run(tvec![enc_frame.clone().into(), dec_out])?
                    .remove(0);
                let logp = log_softmax(logit.as_slice::<f32>()?);

                let mut indexed: Vec<(usize, f32)> = logp.iter().copied().enumerate().collect();
                indexed.sort_by(|a, b| b.1.total_cmp(&a.1));

                let mut candidates: Vec<(usize, f32)> =
                    indexed.iter().take(BEAM_SIZE).copied().collect();
                for &edge_tok in graph.states[hyp.ctx_state].next.keys() {
                    let u = edge_tok as usize;
                    if u < logp.len() && !candidates.iter().any(|&(id, _)| id == u) {
                        candidates.push((u, logp[u]));
                    }
                }

                for (tok_id, lp) in candidates {
                    let tok = tok_id as i32;
                    let mut next = hyp.clone();
                    next.log_prob += lp;
                    if tok == 0 {
                        next.trailing_blanks += 1;
                        if next.trailing_blanks > MAX_TRAILING_BLANKS && next.ctx_state != 0 {
                            next.log_prob -= graph.states[next.ctx_state].node_score;
                            next.ctx_state = 0;
                            next.ac_score = 0.0;
                        }
                    } else {
                        next.trailing_blanks = 0;
                        next.ys.push(tok);
                        // Keep hypothesis history bounded for long-running sessions.
                        if next.ys.len() > 32 {
                            let drain = next.ys.len() - 16;
                            next.ys.drain(..drain);
                        }
                        let (boost, next_state, matched) = graph.forward(next.ctx_state, tok);
                        next.log_prob += boost;
                        let prev_state = next.ctx_state;
                        next.ctx_state = next_state;
                        if next_state == 0 {
                            next.ac_score = 0.0;
                        } else if prev_state == 0 {
                            next.ac_score = lp;
                        } else {
                            next.ac_score += lp;
                        }
                        if let Some(kw_idx) = matched {
                            let (ref phrase, tok_len) = graph.entries[kw_idx];
                            let avg_prob = (next.ac_score / tok_len as f32).exp();
                            if avg_prob >= graph.states[next_state].threshold {
                                let replace =
                                    best_match.as_ref().is_none_or(|prev| avg_prob > prev.score);
                                if replace {
                                    best_match = Some(Detection {
                                        kind,
                                        phrase: phrase.clone(),
                                        score: avg_prob,
                                    });
                                }
                                next.ctx_state = 0;
                                next.ac_score = 0.0;
                            }
                        }
                    }

                    let key_start = next.ys.len().saturating_sub(8);
                    let key = next.ys[key_start..].to_vec();
                    match next_hyps.get_mut(&key) {
                        Some(existing) if existing.log_prob >= next.log_prob => {}
                        _ => {
                            next_hyps.insert(key, next);
                        }
                    }
                }
            }

            let mut sorted: Vec<Hypothesis> = next_hyps.into_values().collect();
            sorted.sort_by(|a, b| b.log_prob.total_cmp(&a.log_prob));
            sorted.truncate(BEAM_SIZE);
            if let Some(top) = sorted.first().map(|h| h.log_prob) {
                for h in &mut sorted {
                    h.log_prob -= top;
                }
            }
            self.hyps = sorted;

            if best_match.is_some() {
                return Ok(best_match);
            }
        }
        Ok(None)
    }
}

fn zero_states(specs: &[(DatumType, Vec<usize>)]) -> Result<Vec<std::sync::Arc<Tensor>>> {
    specs
        .iter()
        .map(|(dt, shape)| {
            let tensor = if *dt == DatumType::I64 {
                Tensor::zero::<i64>(shape)?
            } else {
                Tensor::zero::<f32>(shape)?
            };
            Ok(tensor.into_arc_tensor())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut byte = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if v == 0 {
                break;
            }
        }
    }

    fn test_tokenizer() -> UnigramTokenizer {
        let pieces = [
            ("<blk>", 0.0f32, 4u64),
            ("<sos/eos>", 0.0, 4),
            ("<unk>", 0.0, 2),
            ("\u{2581}HEY", -2.0, 1),
            ("\u{2581}FREE", -2.0, 1),
            ("FALL", -2.0, 1),
            ("\u{2581}FALL", -2.0, 1),
            ("\u{2581}STOP", -2.0, 1),
            ("\u{2581}OTHER", -2.0, 1),
        ];
        let mut model = Vec::new();
        for &(piece, score, kind) in &pieces {
            let mut entry = Vec::new();
            encode_varint((1 << 3) | 2, &mut entry);
            encode_varint(piece.len() as u64, &mut entry);
            entry.extend_from_slice(piece.as_bytes());
            encode_varint((2 << 3) | 5, &mut entry);
            entry.extend_from_slice(&score.to_le_bytes());
            encode_varint(3 << 3, &mut entry);
            encode_varint(kind, &mut entry);

            encode_varint((1 << 3) | 2, &mut model);
            encode_varint(entry.len() as u64, &mut model);
            model.extend_from_slice(&entry);
        }
        UnigramTokenizer::from_bytes(&model).unwrap()
    }

    #[test]
    fn context_graph_matches_compound_and_spaced_variants_and_recovers_via_fail_links() {
        let tok = test_tokenizer();
        let graph = ContextGraph::build(&["hey freefall".into()], &tok, 1.5, 0.25);

        // Compound path: HEY FREE FALL -> reports "hey freefall"
        let (b1, s1, m1) = graph.forward(0, 3);
        assert!(b1 > 0.0 && m1.is_none());
        let (b2, s2, m2) = graph.forward(s1, 4);
        assert!(b2 > 0.0 && m2.is_none());
        let (b3, _s3, m3) = graph.forward(s2, 5);
        assert!(b3 > 0.0);
        assert_eq!(graph.entries[m3.unwrap()].0, "hey freefall");

        // Spaced variant path: HEY FREE _FALL -> also reports "hey freefall"
        let (_, s1, _) = graph.forward(0, 3);
        let (_, s2, _) = graph.forward(s1, 4);
        let (_, _, m3) = graph.forward(s2, 6);
        assert_eq!(graph.entries[m3.unwrap()].0, "hey freefall");

        // Partial match followed by unrelated token resets and recovers cleanly on next HEY.
        let (_, s1, _) = graph.forward(0, 3);
        let (penalty, s_reset, m_none) = graph.forward(s1, 8);
        assert!(penalty < 0.0 && s_reset == 0 && m_none.is_none());
        let (_, s_again, _) = graph.forward(s_reset, 3);
        assert_ne!(s_again, 0);
    }

    #[test]
    #[ignore = "requires FREEFALL_WAKE_MODEL_DIR and optional WAV paths"]
    fn production_spotter_triggers_start_in_standby_and_stop_in_active() -> Result<()> {
        let model_dir = std::env::var("FREEFALL_WAKE_MODEL_DIR")
            .context("Set FREEFALL_WAKE_MODEL_DIR to run this test")?;
        let files = ModelFiles::from_dir(std::path::Path::new(&model_dir))?;
        let mut spotter = KeywordSpotter::load(
            &files,
            &["hey freefall".into()],
            &["stop freefall".into()],
            0.25,
        )?;

        let load_wav_16k = |path: &str| -> Result<Vec<f32>> {
            let mut reader = hound::WavReader::open(path)?;
            let spec = reader.spec();
            let raw: Vec<f32> = reader
                .samples::<i16>()
                .map(|s| f32::from(s.unwrap()) / 32768.0)
                .collect();
            let mut out = vec![0.0f32; 8_000];
            if spec.sample_rate == 16_000 {
                out.extend_from_slice(&raw);
            } else {
                let ratio = f64::from(spec.sample_rate) / 16_000.0;
                let n = (raw.len() as f64 / ratio) as usize;
                for i in 0..n {
                    let pos = i as f64 * ratio;
                    let idx = pos.floor() as usize;
                    let frac = (pos - idx as f64) as f32;
                    let a = raw[idx.min(raw.len() - 1)];
                    let b = raw[(idx + 1).min(raw.len() - 1)];
                    out.push(a + (b - a) * frac);
                }
            }
            out.extend(std::iter::repeat_n(0.0f32, 9_600));
            Ok(out)
        };

        let feed = |spotter: &mut KeywordSpotter, samples: &[f32]| -> Result<Option<Detection>> {
            for chunk in samples.chunks(1_600) {
                if let Some(det) = spotter.accept_samples(chunk)? {
                    return Ok(Some(det));
                }
            }
            Ok(None)
        };

        if let Ok(wake_wav) = std::env::var("FREEFALL_TEST_WAKE_WAV") {
            spotter.set_phase(WakePhase::Standby);
            let det = feed(&mut spotter, &load_wav_16k(&wake_wav)?)?.expect("expected wake match");
            assert_eq!(det.kind, WakeKind::Start);
            assert_eq!(det.phrase, "hey freefall");
        }
        if let Ok(stop_wav) = std::env::var("FREEFALL_TEST_STOP_WAV") {
            spotter.reset_all()?;
            spotter.set_phase(WakePhase::Standby);
            assert!(
                feed(&mut spotter, &load_wav_16k(&stop_wav)?)?.is_none(),
                "stop phrase must not fire in Standby"
            );
            spotter.reset_all()?;
            spotter.set_phase(WakePhase::Active);
            let det = feed(&mut spotter, &load_wav_16k(&stop_wav)?)?.expect("expected stop match");
            assert_eq!(det.kind, WakeKind::Stop);
            assert_eq!(det.phrase, "stop freefall");
        }
        if let Ok(neg_wav) = std::env::var("FREEFALL_TEST_NEG_WAV") {
            spotter.reset_all()?;
            spotter.set_phase(WakePhase::Standby);
            assert!(feed(&mut spotter, &load_wav_16k(&neg_wav)?)?.is_none());
            spotter.reset_all()?;
            spotter.set_phase(WakePhase::Active);
            assert!(feed(&mut spotter, &load_wav_16k(&neg_wav)?)?.is_none());
        }
        Ok(())
    }
}
