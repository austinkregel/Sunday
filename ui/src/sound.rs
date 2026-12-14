//! Plays Chime's sounds and sets how loud the device is, with ALSA's library. Home is the only
//! program that makes any sound, so nothing has to mix it (docs/decisions.md D31).

use std::fs;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use alsa::mixer::{MilliBel, Mixer, SelemId};
use alsa::pcm::{Access, Format, PCM};
use alsa::{Direction, Round, ValueOr};

use crate::cues::Cue;
use crate::threads::AbortOnPanic;
use crate::volume::Volume;

const THEME: &str = "/usr/share/sounds/chime/stereo";
/// The first sound card, as ALSA's configuration has it.
const CARD: &str = "default";
/// The kernel's HD audio driver makes this one for everything that plays. At the start it is off
/// and at zero, and what is behind it is at full (sound/hda/common/codec.c,
/// __snd_hda_add_vmaster).
const CONTROL: &str = "Master";
/// What Chime's files are.
const RATE: u32 = 44_100;

enum Order {
    Play(Cue),
    Volume(Volume),
}

pub struct Sound {
    orders: Sender<Order>,
    problem: Arc<Mutex<Option<String>>>,
}

impl Sound {
    /// Starts the thread, which waits while a sound plays.
    pub fn start(volume: Volume) -> Sound {
        let (orders, todo) = mpsc::channel();
        let problem = Arc::default();
        let sound = Sound { orders, problem: Arc::clone(&problem) };
        sound.set(volume);
        thread::Builder::new()
            .name("sound".into())
            .spawn(move || {
                let _guard = AbortOnPanic;
                work(&todo, volume, &problem);
            })
            .expect("cannot start the sound's thread");
        sound
    }

    pub fn play(&self, cue: Cue) {
        self.order(Order::Play(cue));
    }

    pub fn set(&self, volume: Volume) {
        self.order(Order::Volume(volume));
    }

    fn order(&self, order: Order) {
        self.orders.send(order).expect("the thread runs as long as this");
    }

    /// Why the last thing that was asked for couldn't be done.
    pub fn problem(&self) -> Option<String> {
        self.problem.lock().expect("no thread panics with it").clone()
    }
}

/// Until the program ends.
fn work(todo: &Receiver<Order>, volume: Volume, problem: &Mutex<Option<String>>) {
    let mut volume = volume;
    for order in todo {
        let cue = match order {
            Order::Play(cue) => Some(cue),
            Order::Volume(new) => {
                volume = new;
                None
            }
        };
        // Before each sound too: the card can have come after Home, and it starts in silence.
        let done = set(volume).map_err(|e| format!("{CONTROL}: {e}")).and_then(|()| match cue.filter(|_| volume.level().is_some()) {
            Some(cue) => {
                log::info!("sound: {cue:?}");
                play(&Path::new(THEME).join(format!("{}.wav", cue.name())))
            }
            None => Ok(()),
        });
        if let Err(why) = &done {
            log::error!("sound: {why}");
        }
        *problem.lock().expect("no thread panics with it") = done.err();
    }
}

fn play(file: &Path) -> Result<(), String> {
    let samples = fs::read(file).map_err(|e| e.to_string()).and_then(|bytes| samples(&bytes)).map_err(|e| format!("{}: {e}", file.display()))?;
    send(&samples).map_err(|e| e.to_string())
}

fn send(samples: &[i16]) -> alsa::Result<()> {
    let card = PCM::new(CARD, Direction::Playback, false)?;
    {
        let how = alsa::pcm::HwParams::any(&card)?;
        how.set_access(Access::RWInterleaved)?;
        how.set_format(Format::s16())?;
        how.set_channels(1)?;
        // The library converts it if the card has another one.
        how.set_rate(RATE, ValueOr::Nearest)?;
        card.hw_params(&how)?;
    }
    let to = card.io_i16()?;
    let mut left = samples;
    while !left.is_empty() {
        match to.writei(left) {
            Ok(written) => left = &left[written..],
            // It ran out of sound in between, and goes on.
            Err(e) => card.try_recover(e, true)?,
        }
    }
    card.drain()
}

/// The sound in a WAV file of the kind that Chime writes: one channel of 16 bits.
pub fn samples(file: &[u8]) -> Result<Vec<i16>, String> {
    let chunks = file.strip_prefix(b"RIFF").and_then(|rest| rest.get(4..)).and_then(|rest| rest.strip_prefix(b"WAVE"));
    let mut rest = chunks.ok_or("it isn't a WAV file")?;
    let mut fits = false;
    loop {
        let (head, body) = rest.split_first_chunk::<8>().ok_or("it has no sound in it")?;
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let content = body.get(..length).ok_or("it ends too early")?;
        match &head[..4] {
            b"fmt " => {
                let mut expected = [1u16, 1].map(u16::to_le_bytes).concat();
                expected.extend(RATE.to_le_bytes());
                expected.extend((RATE * 2).to_le_bytes());
                expected.extend([2u16, 16].map(u16::to_le_bytes).concat());
                fits = content.starts_with(&expected);
            }
            b"data" if fits => return Ok(content.as_chunks::<2>().0.iter().map(|sample| i16::from_le_bytes(*sample)).collect()),
            b"data" => return Err("it isn't one channel of 16 bits at 44.1 kHz".to_owned()),
            _ => {}
        }
        // A chunk of an odd length has a byte more.
        rest = body.get(length + length % 2..).ok_or("it has no sound in it")?;
    }
}

fn set(volume: Volume) -> alsa::Result<()> {
    let mixer = Mixer::new(CARD, false)?;
    let control = mixer.find_selem(&SelemId::new(CONTROL, 0)).ok_or_else(|| alsa::Error::unsupported("the sound card has no such control"))?;
    let level = volume.level();
    if let Some(level) = level {
        let (least, most) = control.get_playback_db_range();
        control.set_playback_db_all(loudness(level, least, most), Round::Floor)?;
    }
    control.set_playback_switch_all(level.is_some().into())
}

/// Half the volume should sound half as loud, and a card's own steps are far from that. This is
/// alsamixer's way (alsa-utils, alsamixer/volume_mapping.c).
fn loudness(level: f64, MilliBel(least): MilliBel, MilliBel(most): MilliBel) -> MilliBel {
    const LINEAR_UP_TO: i64 = 2400;
    /// What a card says for silence (SND_CTL_TLV_DB_GAIN_MUTE).
    const SILENCE: i64 = -9_999_999;
    if most - least <= LINEAR_UP_TO {
        return MilliBel((level * (most - least) as f64).round() as i64 + least);
    }
    let floor = if least == SILENCE { 0.0 } else { 10f64.powf((least - most) as f64 / 6000.0) };
    let level = level * (1.0 - floor) + floor;
    MilliBel((6000.0 * level.log10()).round() as i64 + most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_the_volume_is_not_half_the_steps() {
        let at = |level, least, most| loudness(level, MilliBel(least), MilliBel(most)).0;
        assert_eq!(at(1.0, -9525, 0), 0);
        assert!((-1800..-1600).contains(&at(0.5, -9525, 0)), "{}", at(0.5, -9525, 0));
        assert_eq!(at(0.5, -2000, 0), -1000, "a card with few steps");
        assert_eq!(at(0.1, -9_999_999, 0), -6000);
    }

    #[test]
    fn reads_only_what_chime_writes() {
        let wav = |channels: u8, sound: &[u8]| {
            let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
            file.extend([channels, 0, 0x44, 0xac, 0, 0, 0x88, 0x58, 1, 0, 2, 0, 16, 0]);
            file.extend(b"LIST\x01\0\0\0x\0data");
            file.extend((sound.len() as u32).to_le_bytes());
            file.extend(sound);
            file
        };
        assert_eq!(samples(&wav(1, &[1, 0, 0xff, 0xff])), Ok(vec![1, -1]));
        assert!(samples(&wav(2, &[0; 4])).unwrap_err().contains("one channel"));
        assert!(samples(b"OggS").unwrap_err().contains("WAV"));
        assert!(samples(&wav(1, &[0; 4])[..50]).is_err());
    }
}
