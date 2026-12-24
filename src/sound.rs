//! Petits sons fabriqués par l'appli, courts et discrets.

use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use windows_sys::Win32::Media::Audio::*;

pub static ON: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy)]
pub enum Sound {
    Click,
    Toggle,
    Start,
    End,
    Heat,
}

const RATE: f32 = 32_000.0;

/// Une suite de notes : (fréquence, durée en s, volume).
fn wav(notes: &[(f32, f32, f32)]) -> Vec<u8> {
    let mut pcm: Vec<i16> = vec![];
    for (f, d, v) in notes {
        let n = (d * RATE) as usize;
        for i in 0..n {
            let t = i as f32 / RATE;
            // Attaque de 2 ms puis extinction : aucun craquement.
            let env = (t / 0.002).min(1.0) * (-t * 5.5 / d).exp();
            let w = (t * f * std::f32::consts::TAU).sin() + 0.25 * (t * f * 2.0 * std::f32::consts::TAU).sin();
            pcm.push((w * env * v * 20_000.0) as i16);
        }
    }
    pcm.extend([0; 320]);
    let len = (pcm.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + len as usize);
    b.extend(b"RIFF");
    b.extend((36 + len).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend((RATE as u32).to_le_bytes());
    b.extend((RATE as u32 * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(len.to_le_bytes());
    pcm.iter().for_each(|s| b.extend(s.to_le_bytes()));
    b
}

pub fn play(s: Sound) {
    // L'alerte de température passe toujours : elle a son propre réglage.
    if !ON.load(Ordering::Relaxed) && !matches!(s, Sound::Heat) {
        return;
    }
    static BANK: OnceLock<[Vec<u8>; 5]> = OnceLock::new();
    let bank = BANK.get_or_init(|| {
        [
            wav(&[(1250.0, 0.060, 0.36)]),
            wav(&[(940.0, 0.045, 0.30), (1330.0, 0.060, 0.32)]),
            wav(&[(523.0, 0.09, 0.24), (784.0, 0.18, 0.24)]),
            wav(&[(784.0, 0.09, 0.22), (659.0, 0.09, 0.22), (523.0, 0.22, 0.22)]),
            wav(&[(880.0, 0.16, 0.4), (660.0, 0.16, 0.4), (880.0, 0.16, 0.4), (660.0, 0.3, 0.4)]),
        ]
    });
    let i = s as usize;
    unsafe { PlaySoundW(bank[i].as_ptr() as *const u16, std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

/// Dernière fois qu'on s'est servi de l'appli, en millisecondes.
static USED: AtomicU64 = AtomicU64::new(0);
static AWAKE: AtomicBool = AtomicBool::new(false);

fn now() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// Garde la carte son éveillée tant qu'on se sert de l'appli. En veille, elle met plus de
/// temps à se réveiller que ne dure un clic : on ne l'entendrait pas.
pub fn stay_awake() {
    USED.store(now(), Ordering::Relaxed);
    if ON.load(Ordering::Relaxed) && !AWAKE.swap(true, Ordering::Relaxed) {
        std::thread::spawn(|| {
            silence();
            AWAKE.store(false, Ordering::Relaxed);
        });
    }
}

/// Joue du silence en boucle, et s'arrête quinze secondes après le dernier geste : le PC
/// peut alors se mettre en veille comme d'habitude.
fn silence() {
    const IDLE: u64 = 15_000;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE as u32,
        nAvgBytesPerSec: RATE as u32 * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut quiet = vec![0i16; RATE as usize / 2];
    unsafe {
        let mut h: HWAVEOUT = zeroed();
        if waveOutOpen(&mut h, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) != 0 {
            // Pas de carte son : inutile de réessayer à chaque geste.
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        let mut head: WAVEHDR = zeroed();
        head.lpData = quiet.as_mut_ptr() as _;
        head.dwBufferLength = (quiet.len() * 2) as u32;
        let n = size_of::<WAVEHDR>() as u32;
        if waveOutPrepareHeader(h, &mut head, n) == 0 {
            head.dwFlags |= WHDR_BEGINLOOP | WHDR_ENDLOOP;
            head.dwLoops = u32::MAX;
            waveOutWrite(h, &mut head, n);
            while ON.load(Ordering::Relaxed) && now().saturating_sub(USED.load(Ordering::Relaxed)) < IDLE {
                std::thread::sleep(Duration::from_secs(1));
            }
            waveOutReset(h);
            waveOutUnprepareHeader(h, &mut head, n);
        }
        waveOutClose(h);
    }
}
