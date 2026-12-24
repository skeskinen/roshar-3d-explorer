//! Brings the sounds to the speakers of the computer. A browser does that itself, see `web.rs`.

use std::{
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use roshar_sound::{Levels, Mixer, Shot};

use crate::platform::Crew;

struct Said {
    levels: Levels,
    shots: Vec<Shot>,
    share: f32,
}

/// Silent, and out of the way, on a computer without speakers.
#[derive(Default)]
pub struct Speaker {
    thread: Option<Sender<Said>>,
}

impl Speaker {
    pub fn new(_: &Crew) -> Self {
        Self::default()
    }

    /// The user did something, for which browsers wait.
    pub fn wake(&mut self) {}

    /// What is to be heard from now on. `share` is the volume.
    pub fn play(&mut self, levels: &Levels, shots: Vec<Shot>, share: f32) {
        if self.thread.is_none() && share == 0.0 {
            return;
        }
        let thread = self.thread.get_or_insert_with(|| {
            let (say, heard) = channel();
            thread::spawn(move || {
                if let Err(err) = output::run(heard) {
                    eprintln!("There is no sound: {err:#}");
                }
            });
            say
        });
        // Nobody listens where there are no speakers.
        let _ = thread.send(Said {
            levels: *levels,
            shots,
            share,
        });
    }
}

/// Everything that was said since the last samples. Returns false when the program is over.
fn follow(mixer: &mut Mixer, heard: &Receiver<Said>) -> bool {
    use std::sync::mpsc::TryRecvError;
    loop {
        match heard.try_recv() {
            Ok(said) => {
                mixer.set(said.levels);
                mixer.loud = said.share;
                said.shots.iter().for_each(|s| mixer.play(s));
            }
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => return false,
        }
    }
}

/// ALSA, which every Linux has and other sound systems stand in for. It is looked for when it is needed, so that
/// building the program takes no headers and running it no library.
#[cfg(target_os = "linux")]
mod output {
    use std::{
        ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void},
        ptr::null_mut,
        sync::mpsc::Receiver,
    };

    use anyhow::{Context, Result, ensure};
    use libloading::Library;
    use roshar_sound::Mixer;

    use super::{Said, follow};

    const RATE: u32 = 48_000;
    /// Samples a side in one go: 11 ms.
    const FRAMES: usize = 512;
    const LATENCY_US: c_uint = 70_000;
    // From alsa/pcm.h.
    const PLAYBACK: c_int = 0;
    const FLOAT_LE: c_int = 14;
    const INTERLEAVED: c_int = 3;

    type Pcm = *mut c_void;
    type Open = unsafe extern "C" fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int;
    type SetParams =
        unsafe extern "C" fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
    type Write = unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long;
    type Recover = unsafe extern "C" fn(Pcm, c_int, c_int) -> c_int;
    type Close = unsafe extern "C" fn(Pcm) -> c_int;

    pub fn run(heard: Receiver<Said>) -> Result<()> {
        // SAFETY: the types are those of alsa/pcm.h, whose interface has been stable since version 1.0. The handle is
        // used only between opening and closing, on this thread, and the buffer holds as many frames as are named.
        unsafe {
            let alsa = Library::new("libasound.so.2").context("libasound.so.2 is not installed")?;
            let open = alsa.get::<Open>(b"snd_pcm_open\0")?;
            let set_params = alsa.get::<SetParams>(b"snd_pcm_set_params\0")?;
            let write = alsa.get::<Write>(b"snd_pcm_writei\0")?;
            let recover = alsa.get::<Recover>(b"snd_pcm_recover\0")?;
            let close = alsa.get::<Close>(b"snd_pcm_close\0")?;

            let mut pcm: Pcm = null_mut();
            let name = c"default".as_ptr();
            ensure!(
                open(&mut pcm, name, PLAYBACK, 0) >= 0,
                "no device to play it"
            );
            let set = set_params(pcm, FLOAT_LE, INTERLEAVED, 2, RATE, 1, LATENCY_US);
            if set < 0 {
                close(pcm);
                anyhow::bail!("the device does not take it");
            }
            let mut mixer = Mixer::new(RATE);
            let mut samples = vec![0.0f32; FRAMES * 2];
            while follow(&mut mixer, &heard) {
                mixer.fill(&mut samples);
                let mut rest = &samples[..];
                while !rest.is_empty() {
                    let count = write(pcm, rest.as_ptr().cast(), (rest.len() / 2) as c_ulong);
                    if count >= 0 {
                        rest = &rest[count as usize * 2..];
                    } else if recover(pcm, count as c_int, 1) < 0 {
                        close(pcm);
                        anyhow::bail!("the device was taken away");
                    }
                }
            }
            close(pcm);
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use std::{fs, sync::mpsc::channel, thread, time::Duration};

        use roshar_sound::{Level, Levels, Voice};

        use super::*;

        /// Plays into a file by way of ALSA itself. Without the library there is nothing to test.
        #[test]
        fn alsa_takes_the_samples() {
            // SAFETY: only looks whether it can be loaded.
            if unsafe { Library::new("libasound.so.2") }.is_err() {
                return;
            }
            // Beside the test itself.
            let exe = std::env::current_exe().unwrap();
            let dir = exe.parent().unwrap();
            let (out, conf) = (dir.join("alsa.raw"), dir.join("asound.conf"));
            let text = format!(
                "pcm.!default {{ type file slave.pcm \"null\" file \"{}\" format raw }}\n\
                 pcm.null {{ type null }}\n",
                out.display()
            );
            fs::write(&conf, text).unwrap();
            // What an earlier run may have left.
            let _ = fs::remove_file(&out);
            // SAFETY: no other test of this program reads the environment.
            unsafe { std::env::set_var("ALSA_CONFIG_PATH", &conf) };
            let (say, heard) = channel();
            let mut levels = Levels::default();
            levels[Voice::Wind] = Level {
                gain: 1.0,
                ..Level::default()
            };
            let player = thread::spawn(move || run(heard));
            say.send(Said {
                levels,
                shots: Vec::new(),
                share: 1.0,
            })
            .unwrap();
            // Making the sounds takes a few seconds, more on a busy machine.
            let played = || fs::metadata(&out).map_or(0, |m| m.len());
            for _ in 0..600 {
                if played() > 1_000_000 || player.is_finished() {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            drop(say);
            player.join().unwrap().unwrap();
            let bytes = fs::read(&out).unwrap();
            let loudest = (bytes.chunks_exact(4))
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()).abs())
                .fold(0.0, f32::max);
            assert!(
                (0.05..=1.0).contains(&loudest),
                "{loudest}, {} bytes",
                bytes.len()
            );
            fs::remove_file(&out).unwrap();
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod output {
    use std::{sync::mpsc::Receiver, thread, time::Duration};

    use anyhow::{Context, Result};
    use cpal::{
        BufferSize, StreamConfig,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    };
    use roshar_sound::Mixer;

    use super::{Said, follow};

    pub fn run(heard: Receiver<Said>) -> Result<()> {
        let device =
            (cpal::default_host().default_output_device()).context("no device to play it")?;
        let rate = device.default_output_config()?.sample_rate();
        let config = StreamConfig {
            channels: 2,
            sample_rate: rate,
            buffer_size: BufferSize::Default,
        };
        let mut mixer = Mixer::new(rate);
        let fill = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
            follow(&mut mixer, &heard);
            mixer.fill(out);
        };
        let fail = |err| eprintln!("Sound: {err}");
        let stream = device.build_output_stream(config, fill, fail, None)?;
        stream.play()?;
        loop {
            // The stream plays for as long as it is kept.
            thread::sleep(Duration::from_secs(3600));
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod output {
    use std::sync::mpsc::Receiver;

    pub fn run(_: Receiver<super::Said>) -> anyhow::Result<()> {
        anyhow::bail!("not known how to on this system")
    }
}
