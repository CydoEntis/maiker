//! The built-in alert sounds, played for the window by this computer's own player: the same table, the same audio and
//! the same player the daemon uses when no window is open (`maitty_shared::sounds`, `maitty_host_programs::sound`), so a
//! sound is the same wherever it plays. The web view's own audio is not used: it waits for a click in the window first,
//! and on Linux an AppImage's web view may have none.

use maitty_shared::sounds::{self, Sound, Volume};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::Manager;

/// The cache folder the sounds are written to, once each, for the player to open.
const FOLDER: &str = "sounds";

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

/// Play `id` at the loudness `volume` names (`quiet`, `normal`, `loud`), off the main thread; it answers once the sound
/// has played, or with why it could not.
#[tauri::command]
pub async fn play_sound(app: tauri::AppHandle, id: String, volume: String) -> Result<(), String> {
    let sound = sounds::find(&id).ok_or_else(|| format!("There is no sound called {id}"))?;
    let folder = app
        .path()
        .app_cache_dir()
        .map(|dir| dir.join(FOLDER))
        .map_err(|e| format!("This computer has no cache folder for the app: {e}"))?;
    let volume = Volume::of_word(&volume);
    tauri::async_runtime::spawn_blocking(move || {
        let file = sound_file(&folder, sound, volume)?;
        maitty_host_programs::sound::play_wav(&file).map_err(|e| format!("Could not play the sound: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `sound` at `volume` as a WAV file in `folder`, written the first time it is asked for. Its name holds the sound and
/// the loudness, so changing either plays the right one.
fn sound_file(folder: &Path, sound: &Sound, volume: Volume) -> Result<PathBuf, String> {
    let path = folder.join(format!("{}-{}.wav", sound.id, volume.word()));
    if !path.is_file() {
        std::fs::create_dir_all(folder).map_err(|e| format!("Could not make {}: {e}", folder.display()))?;
        maitty_machines::write_atomic(&path, sounds::wav(sound, volume))
            .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_sound_is_written_once_per_loudness() {
        let folder = maitty_test_support::TempFolder::new("gui-sounds").until_test_ends();
        for choice in list_sounds() {
            let sound = sounds::find(choice.id).expect("a listed sound is in the table");
            let quiet = sound_file(&folder, sound, Volume::of_word("quiet")).expect("written");
            let loud = sound_file(&folder, sound, Volume::of_word("loud")).expect("written");
            assert_ne!(quiet, loud, "each loudness has its own file");
            assert_eq!(&std::fs::read(&loud).expect("readable")[..4], b"RIFF");
            assert_eq!(sound_file(&folder, sound, Volume::of_word("loud")).expect("kept"), loud);
        }
        assert!(sounds::find("airhorn").is_none(), "an unknown name is no sound to play");
        assert!(sounds::find("off").is_none(), "off is no sound to play");
    }
}
