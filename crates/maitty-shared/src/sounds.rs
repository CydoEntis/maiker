//! The built-in alert sounds, shared by every app that plays one: the daemon (through the system's player, when no window
//! is open) and the desktop app (in its window). One table and one way of making the audio, so a sound is the same
//! wherever it plays. The sounds are made here rather than borrowed from the system: a system sound means something else
//! already (on Windows, "you can't do that").

/// One built-in sound: a few notes (pitch in Hz, length in ms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sound {
    pub id: &'static str,
    pub label: &'static str,
    notes: &'static [(f32, u32)],
}

/// The sound choice that plays nothing.
pub const OFF: &str = "off";
/// The sound for "needs you" until the person picks another: two rising notes.
pub const DEFAULT_NEEDS: &str = "rising";
/// The sound for "finished" until the person picks another: one soft note.
pub const DEFAULT_DONE: &str = "soft";

pub const SOUNDS: &[Sound] = &[
    Sound { id: "rising", label: "Rising", notes: &[(659.25, 130), (987.77, 240)] },
    Sound { id: "soft", label: "Soft", notes: &[(523.25, 320)] },
    Sound { id: "bell", label: "Bell", notes: &[(880.0, 600)] },
    Sound { id: "ping", label: "Ping", notes: &[(1318.5, 120)] },
    Sound { id: "triple", label: "Triple", notes: &[(523.25, 110), (659.25, 110), (783.99, 240)] },
    Sound { id: "falling", label: "Falling", notes: &[(783.99, 140), (523.25, 300)] },
    Sound { id: "double", label: "Double tap", notes: &[(740.0, 90), (740.0, 200)] },
];

/// Every word a sound setting takes, for a menu: the sounds, then off. Kept in step with `SOUNDS` by a test.
pub const CHOICES: &[&str] = &["rising", "soft", "bell", "ping", "triple", "falling", "double", OFF];

/// The sound named `id`; none for `off` and for a name this build does not know.
pub fn find(id: &str) -> Option<&'static Sound> {
    SOUNDS.iter().find(|sound| sound.id == id)
}

/// How loud a sound is (`notify.volume`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Volume {
    Quiet,
    Normal,
    Loud,
}

impl Volume {
    /// The setting's word as a loudness; anything unknown is `normal`.
    pub fn of_word(word: &str) -> Volume {
        match word {
            "quiet" => Volume::Quiet,
            "loud" => Volume::Loud,
            _ => Volume::Normal,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Volume::Quiet => "quiet",
            Volume::Normal => "normal",
            Volume::Loud => "loud",
        }
    }

    /// Of full scale. Normal is heard, not startling.
    fn level(self) -> f32 {
        match self {
            Volume::Quiet => 0.12,
            Volume::Normal => 0.3,
            Volume::Loud => 0.6,
        }
    }
}

const SAMPLE_RATE: u32 = 22_050;
/// Each note fades in over this long, so it doesn't click.
const ATTACK_MS: f32 = 6.0;

/// `sound` at `volume` as a WAV file's bytes (16-bit mono).
pub fn wav(sound: &Sound, volume: Volume) -> Vec<u8> {
    let mut pcm: Vec<i16> = Vec::new();
    for (hz, ms) in sound.notes {
        let n = SAMPLE_RATE * ms / 1000;
        for i in 0..n {
            let t = i as f32 / SAMPLE_RATE as f32;
            // Rings like a struck note: quick in, dying away; an octave above for colour.
            let fade_in = (t * 1000.0 / ATTACK_MS).min(1.0);
            let fade_out = (-4.0 * i as f32 / n as f32).exp();
            let wave = (std::f32::consts::TAU * hz * t).sin() + 0.25 * (std::f32::consts::TAU * hz * 2.0 * t).sin();
            pcm.push((wave / 1.25 * fade_in * fade_out * volume.level() * f32::from(i16::MAX)) as i16);
        }
    }
    let data_len = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + pcm.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    // PCM, one channel.
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in pcm {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_lists_every_sound_and_then_off() {
        let ids: Vec<&str> = SOUNDS.iter().map(|sound| sound.id).collect();
        assert_eq!(&CHOICES[..CHOICES.len() - 1], ids.as_slice());
        assert_eq!(CHOICES.last(), Some(&OFF));
        assert!(find(DEFAULT_NEEDS).is_some() && find(DEFAULT_DONE).is_some());
        assert!(find(OFF).is_none() && find("nope").is_none());
    }

    #[test]
    fn a_sound_is_a_wav_that_gets_louder_with_the_volume() {
        let sound = find("bell").expect("bell");
        let normal = wav(sound, Volume::Normal);
        assert_eq!(&normal[..4], b"RIFF");
        assert_eq!(&normal[8..12], b"WAVE");
        let peak = |bytes: &[u8]| bytes[44..].as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair).unsigned_abs()).max().unwrap_or(0);
        assert!(peak(&wav(sound, Volume::Quiet)) < peak(&normal) && peak(&normal) < peak(&wav(sound, Volume::Loud)));
    }

    #[test]
    fn an_unknown_volume_word_reads_as_normal() {
        assert_eq!(Volume::of_word("deafening"), Volume::Normal);
        assert_eq!(Volume::of_word(Volume::Loud.word()), Volume::Loud);
    }
}
