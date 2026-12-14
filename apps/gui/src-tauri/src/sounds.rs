//! The built-in alert sounds for the window to play: the same table and the same audio the daemon uses when no window is
//! open (`maitty_shared::sounds`), so a sound is the same wherever it plays.

use maitty_shared::sounds::{self, Volume};
use serde::Serialize;

#[derive(Serialize)]
pub struct SoundChoice {
    id: &'static str,
    label: &'static str,
}

/// The sounds a person can pick, in the order to show them.
#[tauri::command]
pub fn list_sounds() -> Vec<SoundChoice> {
    sounds::SOUNDS.iter().map(|sound| SoundChoice { id: sound.id, label: sound.label }).collect()
}

/// `id` at the loudness `volume` names (`quiet`, `normal`, `loud`) as a WAV file's bytes.
#[tauri::command]
pub fn sound_wav(id: String, volume: String) -> Result<Vec<u8>, String> {
    let sound = sounds::find(&id).ok_or_else(|| format!("There is no sound called {id}"))?;
    Ok(sounds::wav(sound, Volume::of_word(&volume)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_sound_can_be_played_and_an_unknown_one_is_refused() {
        for choice in list_sounds() {
            let wav = sound_wav(choice.id.to_string(), "normal".into()).expect("a listed sound plays");
            assert_eq!(&wav[..4], b"RIFF");
        }
        assert!(sound_wav("airhorn".into(), "normal".into()).is_err());
        assert!(sound_wav("off".into(), "normal".into()).is_err(), "off is no sound to play");
    }
}
