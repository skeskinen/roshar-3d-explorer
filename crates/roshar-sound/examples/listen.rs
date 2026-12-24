//! Writes every voice and every sort of shot as a file: `cargo run --release -p roshar-sound --example listen DIR`

use std::{env, fs, path::PathBuf};

use roshar_sound::{RATE, Sort, VARIANTS, Voice, shot, voice, wav};

fn main() -> std::io::Result<()> {
    let dir = PathBuf::from(env::args().nth(1).expect("a folder for the files"));
    fs::create_dir_all(&dir)?;
    for v in Voice::ALL {
        let [left, right] = voice(v);
        let both: Vec<f32> = left
            .iter()
            .zip(&right)
            .flat_map(|(l, r)| [*l, *r])
            .collect();
        fs::write(
            dir.join(format!("{v:?}.wav").to_lowercase()),
            wav(RATE, &both),
        )?;
    }
    for sort in Sort::ALL {
        // All forms after each other, as in walking.
        let mut both = Vec::new();
        for form in 0..VARIANTS {
            let mut s = shot(sort, form);
            s.resize(s.len().max(RATE as usize * 11 / 20), 0.0);
            both.extend(s.iter().flat_map(|x| [*x, *x]));
        }
        fs::write(
            dir.join(format!("{sort:?}.wav").to_lowercase()),
            wav(RATE, &both),
        )?;
    }
    Ok(())
}
