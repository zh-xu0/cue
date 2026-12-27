//! The models for words and voices, and where they come from.
use crate::download::{download, sha, Download};
use crate::tools;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Model {
    /// Cohere Transcribe 2.0 nano. The best for English, by a test on a real gaming
    /// video, and better and faster than Whisper Small in 12 other languages.
    Nano,
    /// Whisper, for the other languages, and for finding out which one is spoken.
    Base,
    Small,
    /// Nemotron 3 Diarization. It does not hear words, but who is speaking, for
    /// up to eight people.
    Voices,
}

impl Model {
    pub fn file(self) -> &'static str {
        match self {
            Model::Nano => "cohere-transcribe-2.0-nano-Q4_K_M.gguf",
            Model::Base => "ggml-base.bin",
            Model::Small => "ggml-small.bin",
            Model::Voices => "Nemotron-3-Diarization-Q8_0.gguf",
        }
    }
    /// Whether the Nano model knows this language. It cannot tell which language
    /// it hears, so "auto" is left to Whisper.
    pub fn nano_hears(language: &str) -> bool {
        matches!(language, "en" | "ar" | "zh" | "nl" | "fr" | "de" | "it" | "ja" | "ko" | "pl" | "pt" | "es" | "vi")
    }
    pub fn megabytes(self) -> u64 {
        self.facts().0.div_ceil(1_000_000)
    }
    /// The helper program that runs this model.
    pub fn program(self) -> &'static str {
        match self {
            Model::Nano | Model::Voices => "transcribe-cli",
            Model::Base | Model::Small => "whisper-cli",
        }
    }
    /// Whisper's name for this model's word-timing settings.
    pub(super) fn preset(self) -> Option<&'static str> {
        match self {
            Model::Nano | Model::Voices => None,
            Model::Base => Some("base"),
            Model::Small => Some("small"),
        }
    }
    pub fn path(self) -> PathBuf {
        tools::data_dir().join("models").join(self.file())
    }
    /// The exact size and SHA-256 of the file.
    fn facts(self) -> (u64, &'static str) {
        match self {
            Model::Nano => (334_728_224, "96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81"),
            Model::Base => (147_951_465, "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe"),
            Model::Small => (487_601_967, "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b"),
            Model::Voices => (108_664_384, "8bb6dbb3de10c94f2b413e83e0219f6a7c4a86e3a9be3074e2b46e17b9770028"),
        }
    }
    pub fn ready(self) -> bool {
        std::fs::metadata(self.path()).is_ok_and(|m| m.is_file() && m.len() == self.facts().0)
    }
    pub fn remove_damaged(self) -> bool {
        remove_damaged(&self.path(), self.facts().1)
    }
    pub fn fetch(self, cancel: &AtomicBool, progress: impl Fn(Download)) -> Result<(), String> {
        // A fixed version, so everyone gets the file that was tested.
        let version = match self {
            Model::Nano => "handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11",
            Model::Voices => "handy-computer/Nemotron-3-Diarization-gguf/resolve/dfb4385f5adcd8a108821404b787dbf3835b4590",
            Model::Base | Model::Small => "ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1",
        };
        let url = format!("https://huggingface.co/{version}/{}", self.file());
        let what = if self == Model::Voices { "The model for voices" } else { "The speech model" };
        download(what, &url, &self.path(), self.facts(), cancel, progress)
    }
}

/// Deletes a file if it is not what was downloaded, and returns whether it did.
/// This reads all of it.
fn remove_damaged(file: &Path, sum: &str) -> bool {
    sha(file).is_ok_and(|s| s != sum) && std::fs::remove_file(file).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_model_is_deleted() {
        let dir = crate::tools::TempDir::new().unwrap();
        let file = dir.path().join("model.bin");
        std::fs::write(&file, "abc").unwrap();
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(!remove_damaged(&file, sum) && file.exists());
        std::fs::write(&file, "abd").unwrap();
        assert!(remove_damaged(&file, sum) && !file.exists() && !remove_damaged(&file, sum));
    }

    /// Fetches two real models, 148 and 109 MB: `XDG_DATA_HOME=/some/empty/folder cargo test --lib real_download -- --ignored --nocapture`
    #[test]
    #[ignore = "uses the internet"]
    fn real_download() {
        for model in [Model::Voices, Model::Base] {
            model.fetch(&AtomicBool::new(false), |d| println!("{}  {}", d.amount(), d.pace())).unwrap();
            assert!(model.ready());
        }
    }
}
