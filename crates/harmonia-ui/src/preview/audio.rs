//! Dati di un file audio: formato, durata e qualità. Si leggono le intestazioni, senza decodificare il suono.

use std::io::Cursor;

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::probe::Probe;

use super::{Facts, Loaded};

/// Formato secondo l'estensione. I contenitori che di solito sono video (`.mp4`, `.3gp`) non contano come audio.
pub(super) fn format_of(extension: &str) -> Option<FileType> {
    match extension {
        "mp4" | "m4v" | "3gp" => None,
        "oga" => Some(FileType::Vorbis),
        _ => FileType::from_ext(extension),
    }
}

/// Il formato si riconosce dal contenuto; `format` vale se non ci si riesce.
pub(super) fn load(data: &[u8], format: FileType) -> Result<Loaded, String> {
    let probe = Probe::with_file_type(Cursor::new(data), format)
        .options(ParseOptions::new().read_tags(false).read_cover_art(false))
        .guess_file_type()
        .map_err(|e| e.to_string())?;
    let file = probe.read().map_err(|e| e.to_string())?;
    let p = file.properties();
    Ok(Loaded {
        facts: Facts::Audio {
            format: name(file.file_type()),
            duration: p.duration(),
            kbps: p.audio_bitrate().or(p.overall_bitrate()).filter(|n| *n > 0),
            hertz: p.sample_rate(),
            channels: p.channels(),
            bits: p.bit_depth(),
        },
        picture: None,
    })
}

fn name(format: FileType) -> &'static str {
    match format {
        FileType::Aac => "AAC",
        FileType::Aiff => "AIFF",
        FileType::Ape => "Monkey's Audio",
        FileType::Dff | FileType::Dsf => "DSD",
        FileType::Flac => "FLAC",
        FileType::Mpeg => "MP3",
        FileType::Mp4 => "MP4 (M4A)",
        FileType::Mpc => "Musepack",
        FileType::Opus => "Opus",
        FileType::Vorbis => "Ogg Vorbis",
        FileType::Speex => "Speex",
        FileType::Wav => "WAV",
        FileType::WavPack => "WavPack",
        _ => "Audio",
    }
}
