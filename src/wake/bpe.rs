//! Pure-Rust SentencePiece Unigram tokenizer for `bpe.model` files.
use std::{collections::HashMap, fs, path::Path};

use anyhow::{Context, Result, bail, ensure};

const SPACE_MARKER: char = '\u{2581}';
const UNK_ID: i32 = 2;

#[derive(Clone, Debug)]
pub struct UnigramTokenizer {
    #[cfg(test)]
    pieces: Vec<String>,
    by_piece: HashMap<String, (i32, f32)>,
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *bytes
            .get(*pos)
            .context("Unexpected EOF reading SentencePiece varint")?;
        *pos += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
        ensure!(shift < 64, "Malformed varint in SentencePiece model");
    }
}

fn iter_protobuf_fields(bytes: &[u8]) -> Result<Vec<(u64, u64, &[u8])>> {
    let mut pos = 0;
    let mut fields = Vec::new();
    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 7;
        match wire_type {
            0 => {
                let start = pos;
                let _ = read_varint(bytes, &mut pos)?;
                fields.push((field_num, wire_type, &bytes[start..pos]));
            }
            1 => {
                ensure!(pos + 8 <= bytes.len(), "Truncated 64-bit protobuf field");
                fields.push((field_num, wire_type, &bytes[pos..pos + 8]));
                pos += 8;
            }
            2 => {
                let len = read_varint(bytes, &mut pos)? as usize;
                ensure!(pos + len <= bytes.len(), "Truncated length-delimited field");
                fields.push((field_num, wire_type, &bytes[pos..pos + len]));
                pos += len;
            }
            5 => {
                ensure!(pos + 4 <= bytes.len(), "Truncated 32-bit protobuf field");
                fields.push((field_num, wire_type, &bytes[pos..pos + 4]));
                pos += 4;
            }
            other => bail!("Unsupported protobuf wire type {other} in SentencePiece model"),
        }
    }
    Ok(fields)
}

impl UnigramTokenizer {
    pub fn from_file(path: &Path) -> Result<Self> {
        let data = fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
        Self::from_bytes(&data)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        let mut count = 0i32;
        #[cfg(test)]
        let mut pieces = Vec::new();
        let mut by_piece = HashMap::new();
        for (field_num, wire_type, val) in iter_protobuf_fields(data)? {
            // ModelProto.pieces is field 1 (length-delimited SentencePiece message).
            if field_num == 1 && wire_type == 2 {
                let mut piece = String::new();
                let mut score = 0.0f32;
                let mut kind = 1u64; // NORMAL
                for (pfn, pwt, pval) in iter_protobuf_fields(val)? {
                    match (pfn, pwt) {
                        (1, 2) => {
                            piece = String::from_utf8(pval.to_vec())
                                .context("Non-UTF-8 token in SentencePiece model")?;
                        }
                        (2, 5) => {
                            score = f32::from_le_bytes(pval.try_into()?);
                        }
                        (3, 0) => {
                            let mut idx = 0;
                            kind = read_varint(pval, &mut idx)?;
                        }
                        _ => {}
                    }
                }
                let id = count;
                count += 1;
                if kind == 1 {
                    by_piece.insert(piece.clone(), (id, score));
                }
                #[cfg(test)]
                pieces.push(piece);
            }
        }
        ensure!(count > 0, "SentencePiece model contained no pieces");
        Ok(Self {
            #[cfg(test)]
            pieces,
            by_piece,
        })
    }

    pub fn encode(&self, phrase: &str) -> Vec<i32> {
        let cleaned: String = phrase
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '\'' {
                    c.to_ascii_uppercase()
                } else {
                    ' '
                }
            })
            .collect();
        let words: Vec<&str> = cleaned.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut normalized = String::new();
        for word in words {
            normalized.push(SPACE_MARKER);
            normalized.push_str(word);
        }

        let char_starts: Vec<usize> = normalized.char_indices().map(|(i, _)| i).collect();
        let n = char_starts.len();
        let mut boundaries = char_starts;
        boundaries.push(normalized.len());

        let mut best_score = vec![f32::NEG_INFINITY; n + 1];
        let mut back = vec![(0usize, UNK_ID); n + 1];
        best_score[0] = 0.0;

        for i in 0..n {
            if !best_score[i].is_finite() {
                continue;
            }
            let start = boundaries[i];
            let mut matched = false;
            for j in (i + 1)..=n {
                let piece = &normalized[start..boundaries[j]];
                if let Some(&(id, score)) = self.by_piece.get(piece) {
                    matched = true;
                    let candidate = best_score[i] + score;
                    if candidate > best_score[j] {
                        best_score[j] = candidate;
                        back[j] = (i, id);
                    }
                }
            }
            if !matched {
                let candidate = best_score[i] - 100.0;
                if candidate > best_score[i + 1] {
                    best_score[i + 1] = candidate;
                    back[i + 1] = (i, UNK_ID);
                }
            }
        }

        let mut ids = Vec::new();
        let mut cursor = n;
        while cursor > 0 {
            let (prev, id) = back[cursor];
            ids.push(id);
            cursor = prev;
        }
        ids.reverse();
        ids
    }

    #[cfg(test)]
    pub fn piece(&self, id: i32) -> Option<&str> {
        self.pieces.get(id as usize).map(String::as_str)
    }
}

/// Expand compound wake phrases like `"hey freefall"` with a two-word acoustic
/// variant (`"hey free fall"`) so BPE subword models match both pronunciations
/// while reporting the original display phrase.
pub fn expand_phrase_variants(phrase: &str) -> Vec<String> {
    let trimmed = phrase.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out = vec![trimmed.to_owned()];
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("freefall") {
        let spaced = replace_case_insensitive(trimmed, "freefall", "free fall");
        if spaced.to_ascii_lowercase() != lower {
            out.push(spaced);
        }
    }
    out
}

fn replace_case_insensitive(input: &str, needle: &str, replacement: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len() + 4);
    let mut cursor = 0;
    while let Some(pos) = lower[cursor..].find(needle) {
        let abs = cursor + pos;
        out.push_str(&input[cursor..abs]);
        out.push_str(replacement);
        cursor = abs + needle.len();
    }
    out.push_str(&input[cursor..]);
    out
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

    fn build_synthetic_model(pieces: &[(&str, f32, u64)]) -> Vec<u8> {
        let mut model = Vec::new();
        for &(piece, score, kind) in pieces {
            let mut entry = Vec::new();
            // field 1: piece (bytes)
            encode_varint((1 << 3) | 2, &mut entry);
            encode_varint(piece.len() as u64, &mut entry);
            entry.extend_from_slice(piece.as_bytes());
            // field 2: score (fixed32)
            encode_varint((2 << 3) | 5, &mut entry);
            entry.extend_from_slice(&score.to_le_bytes());
            // field 3: type (varint, wire type 0)
            encode_varint(3 << 3, &mut entry);
            encode_varint(kind, &mut entry);

            encode_varint((1 << 3) | 2, &mut model);
            encode_varint(entry.len() as u64, &mut model);
            model.extend_from_slice(&entry);
        }
        model
    }

    #[test]
    fn unigram_viterbi_selects_highest_scoring_subword_path() -> Result<()> {
        let bytes = build_synthetic_model(&[
            ("<blk>", 0.0, 4),
            ("<sos/eos>", 0.0, 4),
            ("<unk>", 0.0, 2),
            ("\u{2581}HE", -2.0, 1),
            ("Y", -1.5, 1),
            ("\u{2581}H", -3.0, 1),
            ("E", -2.5, 1),
            ("\u{2581}FREE", -2.0, 1),
            ("FALL", -2.2, 1),
        ]);
        let tok = UnigramTokenizer::from_bytes(&bytes)?;
        let ids = tok.encode("Hey, freefall!");
        let names: Vec<_> = ids.iter().map(|&id| tok.piece(id).unwrap()).collect();
        assert_eq!(names, ["\u{2581}HE", "Y", "\u{2581}FREE", "FALL"]);
        Ok(())
    }

    #[test]
    fn freefall_phrase_adds_two_word_variant() {
        assert_eq!(
            expand_phrase_variants("hey freefall"),
            vec!["hey freefall", "hey free fall"]
        );
        assert_eq!(
            expand_phrase_variants("stop freefall"),
            vec!["stop freefall", "stop free fall"]
        );
        assert_eq!(expand_phrase_variants("wake up"), vec!["wake up"]);
    }
}
