//! Offline Zipformer KWS model discovery and verified first-use download.
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use bzip2_rs::DecoderReader;
use reqwest::Client;
use sha2::{Digest, Sha256};

use crate::options::default_data_dir;

pub const MODEL_DIR_NAME: &str = "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01";
pub const MODEL_ARCHIVE_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01.tar.bz2";
pub const MODEL_ARCHIVE_SHA256: &str =
    "f170013b4716e41b62b9bfd809687c207cef798ef9bc6534d524e17af9b6561a";

const ENCODER_FILE: &str = "encoder-epoch-12-avg-2-chunk-16-left-64.onnx";
const DECODER_FILE: &str = "decoder-epoch-12-avg-2-chunk-16-left-64.onnx";
const JOINER_FILE: &str = "joiner-epoch-12-avg-2-chunk-16-left-64.onnx";
const BPE_FILE: &str = "bpe.model";

#[derive(Clone, Debug)]
pub struct ModelFiles {
    pub dir: PathBuf,
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub bpe_model: PathBuf,
}

impl ModelFiles {
    pub fn from_dir(dir: &Path) -> Result<Self> {
        let encoder = find_fp32_onnx(dir, "encoder", ENCODER_FILE)?;
        let decoder = find_fp32_onnx(dir, "decoder", DECODER_FILE)?;
        let joiner = find_fp32_onnx(dir, "joiner", JOINER_FILE)?;
        let bpe_model = dir.join(BPE_FILE);
        ensure!(
            bpe_model.is_file(),
            "Missing {} in {}",
            BPE_FILE,
            dir.display()
        );
        Ok(Self {
            dir: dir.to_path_buf(),
            encoder,
            decoder,
            joiner,
            bpe_model,
        })
    }
}

fn find_fp32_onnx(dir: &Path, prefix: &str, preferred: &str) -> Result<PathBuf> {
    let direct = dir.join(preferred);
    if direct.is_file() {
        return Ok(direct);
    }
    if let Ok(entries) = fs::read_dir(dir) {
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name().and_then(|n| n.to_str()).is_some_and(|name| {
                        name.starts_with(prefix)
                            && name.ends_with(".onnx")
                            && !name.ends_with(".int8.onnx")
                    })
            })
            .collect();
        candidates.sort();
        if let Some(found) = candidates.into_iter().next() {
            return Ok(found);
        }
    }
    bail!(
        "Missing {prefix} ONNX model ({preferred}) in {}",
        dir.display()
    );
}

pub fn default_model_dir() -> Result<PathBuf> {
    let data = default_data_dir().context("Could not determine local data directory")?;
    Ok(data.join("freefall").join("models").join(MODEL_DIR_NAME))
}

pub fn resolve_cached(configured: Option<&Path>) -> Result<Option<ModelFiles>> {
    if let Some(dir) = configured {
        return Ok(Some(ModelFiles::from_dir(dir)?));
    }
    if let Some(env_dir) = env::var_os("FREEFALL_WAKE_MODEL_DIR").filter(|v| !v.is_empty()) {
        return Ok(Some(ModelFiles::from_dir(Path::new(&env_dir))?));
    }
    let default_dir = default_model_dir()?;
    if default_dir.is_dir()
        && let Ok(files) = ModelFiles::from_dir(&default_dir)
    {
        return Ok(Some(files));
    }
    Ok(None)
}

/// Ensure the offline KWS model is available locally, downloading and verifying
/// its SHA-256 checksum on first use if no custom directory was specified.
pub async fn ensure_model(
    configured: Option<&Path>,
    mut on_status: impl FnMut(&str),
) -> Result<ModelFiles> {
    if let Some(files) = resolve_cached(configured)? {
        return Ok(files);
    }
    let target_dir = default_model_dir()?;
    let parent = target_dir
        .parent()
        .context("Invalid wake-word model directory")?;
    fs::create_dir_all(parent).with_context(|| format!("Creating {}", parent.display()))?;

    on_status("Downloading offline wake-word model (~17 MB)…");
    let client = Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .context("Building HTTP client for wake-word model download")?;
    let response = client
        .get(MODEL_ARCHIVE_URL)
        .send()
        .await
        .context("Downloading wake-word model archive")?
        .error_for_status()
        .context("Wake-word model download returned an HTTP error")?;
    let archive_bytes = response
        .bytes()
        .await
        .context("Reading wake-word model archive")?;

    let mut hasher = Sha256::new();
    hasher.update(&archive_bytes);
    let actual_sha = format!("{:x}", hasher.finalize());
    ensure!(
        actual_sha == MODEL_ARCHIVE_SHA256,
        "Wake-word model checksum mismatch (expected {MODEL_ARCHIVE_SHA256}, got {actual_sha})"
    );

    on_status("Extracting wake-word model…");
    let target_clone = target_dir.clone();
    tokio::task::spawn_blocking(move || extract_archive(&archive_bytes, &target_clone))
        .await
        .context("Wake-word model extraction panicked")??;

    ModelFiles::from_dir(&target_dir)
}

fn extract_archive(archive_bytes: &[u8], target_dir: &Path) -> Result<()> {
    let parent = target_dir
        .parent()
        .context("Invalid wake-word model destination")?;
    let staging = tempfile::Builder::new()
        .prefix(".freefall-wake-model-")
        .tempdir_in(parent)
        .context("Creating staging directory for wake-word model")?;

    let decoder = DecoderReader::new(io::Cursor::new(archive_bytes));
    let mut archive = tar::Archive::new(decoder);
    let needed = [ENCODER_FILE, DECODER_FILE, JOINER_FILE, BPE_FILE];

    for entry in archive.entries().context("Reading model tar archive")? {
        let mut entry = entry.context("Reading entry from model archive")?;
        let path = entry.path().context("Reading archive entry path")?;
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !needed.contains(&name) {
            continue;
        }
        let dest = staging.path().join(name);
        let mut file =
            fs::File::create(&dest).with_context(|| format!("Creating {}", dest.display()))?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
        }
    }

    // Verify everything extracted before swapping into place.
    ModelFiles::from_dir(staging.path())?;

    if target_dir.exists() {
        let _ = fs::remove_dir_all(target_dir);
    }
    let staged_path = staging.keep();
    if let Err(e) = fs::rename(&staged_path, target_dir) {
        let _ = fs::remove_dir_all(&staged_path);
        return Err(e).with_context(|| format!("Installing model to {}", target_dir.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_files_validates_required_entries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(ModelFiles::from_dir(dir.path()).is_err());

        for name in [ENCODER_FILE, DECODER_FILE, JOINER_FILE, BPE_FILE] {
            fs::write(dir.path().join(name), b"stub")?;
        }
        let files = ModelFiles::from_dir(dir.path())?;
        assert_eq!(files.encoder.file_name().unwrap(), ENCODER_FILE);
        assert_eq!(files.bpe_model.file_name().unwrap(), BPE_FILE);
        Ok(())
    }
}
