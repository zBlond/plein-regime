//! Images par seconde, mesurées par Windows lui-même.
//!
//! Même principe que PresentMon : Windows signale chaque image affichée via son
//! journal de traçage (ETW). Rien n'est injecté dans le jeu ni lu dans sa mémoire.

use std::collections::{BTreeSet, HashMap};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null;
use std::sync::Mutex;
use std::time::Instant;

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, FILETIME};
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;

use crate::win::wide;

const DXGI: GUID = GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
const D3D9: GUID = GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9);
/// Noyau graphique : seul moyen de voir OpenGL et Vulkan (Minecraft…).
const KERNEL: GUID = GUID::from_u128(0x802EC45A_1E99_4B83_9920_87C98277BA9D);
const KERNEL_PRESENT: u64 = 0x800_0000;

const SESSION: &str = "PleinRegimeImages";

/// Durées d'images rangées par dixième de milliseconde, jusqu'à 400 ms.
/// Au-delà c'est un chargement ou une pause, pas une image lente.
const BINS: usize = 4000;

/// Une saccade : une image d'au moins 50 ms, et bien plus longue que les précédentes. Un
/// jeu qui tourne à 15 images par seconde est lent, pas saccadé. En centaines de ns.
const HITCH: i64 = 500_000;
const HITCH_RATIO: f64 = 2.5;
/// Plusieurs images lentes à la suite font une seule saccade.
const SAME_HITCH: i64 = 10_000_000;
/// Au-delà, c'est une pause ou un chargement.
const PAUSE: i64 = 20_000_000;
/// La première minute passée devant le jeu ne compte pas : le lancement saccade toujours.
const WARM_UP: i64 = 600_000_000;
/// Un jeu qui revient au premier plan se remet en route : ses à-coups viennent du changement
/// de fenêtre.
const COME_BACK: i64 = 50_000_000;
/// Durées des saccades, en centaines de ns, pour le journal.
const LONG: [i64; 3] = [700_000, 1_000_000, 2_000_000];

struct Flux {
    last: i64,
    bins: Vec<u32>,
    frames: u64,
    total: i64,
    recent: u32,
    /// Temps passé devant le jeu.
    seen: i64,
    /// Durée habituelle d'une image, tenue à jour.
    usual: f64,
    hitches: u32,
    last_hitch: i64,
    /// L'image la plus longue de la saccade en cours.
    longest: i64,
    /// Saccades de moins de 70 ms, de 70 à 100, de 100 à 200, et au-delà.
    lengths: [u32; 4],
    /// Temps pendant lequel on a guetté les saccades.
    watched: i64,
}

impl Flux {
    /// Range la saccade qui vient de finir selon sa durée.
    fn close_hitch(&mut self) {
        if self.longest > 0 {
            self.lengths[LONG.iter().filter(|l| self.longest >= **l).count()] += 1;
            self.longest = 0;
        }
    }
}

struct State {
    pids: Vec<u32>,
    /// Le jeu est derrière une autre fenêtre : beaucoup ralentissent exprès, ça ne compte pas.
    away: bool,
    /// Heure du dernier retour au premier plan. Windows livre les images avec jusqu'à une
    /// seconde de retard : celles d'avant le retour ne comptent pas non plus.
    back: i64,
    flows: HashMap<Key, Flux>,
    polled: Instant,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn same(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn record(pid: u32, source: u8, key: u64, stamp: i64) {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_mut() else { return };
    if !s.pids.contains(&pid) {
        return;
    }
    let (away, back) = (s.away, s.back);
    let f = s.flows.entry((pid, source, key)).or_insert_with(|| Flux {
        last: 0,
        bins: vec![0; BINS],
        frames: 0,
        total: 0,
        recent: 0,
        seen: 0,
        usual: 0.0,
        hitches: 0,
        last_hitch: 0,
        longest: 0,
        lengths: [0; 4],
        watched: 0,
    });
    f.recent += 1;
    if away || stamp < back {
        // La première image du retour mesurerait toute l'absence.
        f.last = 0;
        return;
    }
    if stamp <= f.last {
        // Arrivée dans le désordre : la compter ferait un faux trou juste après.
        return;
    }
    let dt = if f.last > 0 { stamp - f.last } else { PAUSE };
    f.last = stamp;
    if dt < PAUSE {
        let d = dt as f64;
        f.seen += dt;
        if f.usual == 0.0 {
            f.usual = d;
        }
        if f.seen > WARM_UP && stamp - back > COME_BACK {
            f.watched += dt;
            if dt >= HITCH && d >= HITCH_RATIO * f.usual {
                if stamp - f.last_hitch > SAME_HITCH {
                    f.close_hitch();
                    f.hitches += 1;
                }
                f.longest = f.longest.max(dt);
                f.last_hitch = stamp;
            }
        }
        f.usual = f.usual * 0.95 + d.min(4.0 * f.usual) * 0.05;
    }
    let bin = (dt / 1000) as usize; // unités de 100 ns → dixièmes de ms
    if bin < BINS {
        f.bins[bin] += 1;
        f.frames += 1;
        f.total += dt;
    }
}

unsafe extern "system" fn on_event(r: *mut EVENT_RECORD) {
    let r = &*r;
    let (h, id) = (&r.EventHeader, r.EventHeader.EventDescriptor.Id);
    let source = if same(&h.ProviderId, &DXGI) && matches!(id, 42 | 55) {
        0
    } else if same(&h.ProviderId, &D3D9) && id == 1 {
        1
    } else if same(&h.ProviderId, &KERNEL) && id == 184 {
        2
    } else {
        return;
    };
    // Premier champ des événements DXGI et D3D9 : l'adresse de la fenêtre de rendu.
    let key = if source < 2 && r.UserDataLength >= 8 && !r.UserData.is_null() {
        std::ptr::read_unaligned(r.UserData as *const u64)
    } else {
        0
    };
    record(h.ProcessId, source, key, h.TimeStamp);
}

/// Propriétés de session suivies de la place pour son nom, comme l'exige Windows.
fn properties() -> Vec<u64> {
    let bytes = size_of::<EVENT_TRACE_PROPERTIES>() + 2 * 128;
    let mut buf = vec![0u64; bytes.div_ceil(8)];
    let p = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
    p.Wnode.BufferSize = bytes as u32;
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.Wnode.ClientContext = 1; // horloge précise
    p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p.FlushTimer = 1;
    p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    buf
}

/// Ferme une session restée ouverte après un arrêt brutal.
pub fn stop_leftover() {
    let mut p = properties();
    unsafe {
        ControlTraceW(CONTROLTRACE_HANDLE { Value: 0 }, wide(SESSION).as_ptr(), p.as_mut_ptr() as _, EVENT_TRACE_CONTROL_STOP)
    };
}

unsafe fn enable(h: CONTROLTRACE_HANDLE, provider: &GUID, keyword: u64, ids: &[u16]) -> bool {
    // EVENT_FILTER_EVENT_ID : { FilterIn: u8, réservé: u8, Count: u16, Events: [u16] }
    let mut f: Vec<u16> = vec![1, ids.len() as u16];
    f.extend_from_slice(ids);
    let mut d = EVENT_FILTER_DESCRIPTOR { Ptr: f.as_ptr() as u64, Size: (f.len() * 2) as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
    let mut p: ENABLE_TRACE_PARAMETERS = zeroed();
    p.Version = ENABLE_TRACE_PARAMETERS_VERSION_2;
    p.EnableFilterDesc = &mut d;
    p.FilterDescCount = 1;
    let on = |p: *const ENABLE_TRACE_PARAMETERS| EnableTraceEx2(h, provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER, 5, keyword, 0, 0, p);
    let r = on(&p);
    if r == ERROR_SUCCESS {
        return true;
    }
    // Tri refusé : on reçoit alors tout, et `on_event` trie lui-même.
    let again = on(null());
    crate::config::log(&format!("  mesure des images : codes {r} et {again}"));
    again == ERROR_SUCCESS
}

pub struct Fps {
    session: CONTROLTRACE_HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Score {
    pub avg: f32,
    /// Le pire centième des images.
    pub low: f32,
    /// Saccades comptées. Rien avant la 2.8, et pour une partie trop courte.
    #[serde(default)]
    pub hitches: Option<u32>,
    /// Secondes pendant lesquelles on les a comptées.
    #[serde(default)]
    pub watched: u32,
}

impl Score {
    /// Saccades par minute.
    pub fn per_minute(&self) -> Option<f32> {
        self.hitches.filter(|_| self.watched > 0).map(|h| h as f32 * 60.0 / self.watched as f32)
    }
}

impl Fps {
    pub fn start(pids: Vec<u32>) -> Result<Fps, u32> {
        stop_leftover();
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(State { pids, away: false, back: 0, flows: HashMap::new(), polled: Instant::now() });
        unsafe {
            let mut p = properties();
            let mut h = CONTROLTRACE_HANDLE { Value: 0 };
            let r = StartTraceW(&mut h, wide(SESSION).as_ptr(), p.as_mut_ptr() as _);
            if r != ERROR_SUCCESS || h.Value == 0 {
                return Err(if r == ERROR_SUCCESS { ERROR_ALREADY_EXISTS } else { r });
            }
            let mut me = Fps { session: h, thread: None };
            // Tous les mots-clés : avec zéro, certains fournisseurs n'envoient rien.
            let a = enable(h, &DXGI, u64::MAX, &[42, 55]);
            let b = enable(h, &D3D9, u64::MAX, &[1]);
            let c = enable(h, &KERNEL, KERNEL_PRESENT, &[184]);
            if !(a || b || c) {
                return Err(u32::MAX);
            }
            me.thread = Some(std::thread::spawn(|| {
                let mut name = wide(SESSION);
                let mut log: EVENT_TRACE_LOGFILEW = zeroed();
                log.LoggerName = name.as_mut_ptr();
                log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
                log.Anonymous2.EventRecordCallback = Some(on_event);
                log.Context = std::ptr::null_mut::<c_void>();
                let t = OpenTraceW(&mut log);
                if t.Value != u64::MAX {
                    ProcessTrace(&t, 1, null(), null()); // rend la main quand la session s'arrête
                    CloseTrace(t);
                }
            }));
            Ok(me)
        }
    }

    pub fn follow(&self, pids: Vec<u32>) {
        if let Some(s) = STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            s.pids = pids;
        }
    }

    /// Dit si le jeu est derrière une autre fenêtre : ses images ne comptent plus.
    pub fn away(&self, on: bool) {
        if let Some(s) = STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            set_away(s, on, now());
        }
    }

    /// Durée des saccades, pour le journal. Vide s'il n'y en a pas.
    pub fn lengths(&self) -> String {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = g.as_mut() else { return String::new() };
        let Some(key) = pick_key(&s.flows) else { return String::new() };
        let f = s.flows.get_mut(&key).unwrap();
        f.close_hitch();
        let [a, b, c, d] = f.lengths;
        if f.hitches == 0 { String::new() } else { format!("moins de 70 ms : {a}, de 70 à 100 : {b}, de 100 à 200 : {c}, plus : {d}") }
    }

    /// D'où viennent les images comptées, pour le journal. La source retenue est entre crochets.
    pub fn sources(&self) -> String {
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = g.as_ref() else { return String::new() };
        let main = pick_key(&s.flows);
        let mut l: Vec<_> = s.flows.iter().filter(|(_, f)| f.frames > 60).collect();
        l.sort_by_key(|(_, f)| std::cmp::Reverse(f.frames));
        let say = |(k, f): (&Key, &Flux)| {
            let t = format!("{} {} (programme {})", ["DirectX", "DirectX 9", "OpenGL ou Vulkan"][k.1 as usize], f.frames, k.0);
            if main == Some(*k) { format!("[{t}]") } else { t }
        };
        l.into_iter().take(4).map(say).collect::<Vec<_>>().join(", ")
    }

    /// Saccades depuis le début.
    pub fn hitches(&self) -> u32 {
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref().and_then(|s| pick(&s.flows)).map_or(0, |f| f.hitches)
    }

    /// Images par seconde depuis le dernier appel.
    pub fn live(&self) -> Option<f32> {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let s = g.as_mut()?;
        let dt = s.polled.elapsed().as_secs_f32();
        s.polled = Instant::now();
        // Le flux principal ne bouge plus : le jeu vient de prendre la suite de son lanceur.
        let best = pick(&s.flows)
            .map(|f| f.recent)
            .filter(|n| *n > 0)
            .or_else(|| main_key(&s.flows, 0, |f| f.recent as u64).map(|k| s.flows[&k].recent));
        s.flows.values_mut().for_each(|f| f.recent = 0);
        best.filter(|n| *n > 0 && dt > 0.2).map(|n| n as f32 / dt)
    }

    pub fn score(&self) -> Option<Score> {
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        pick(&g.as_ref()?.flows).filter(|f| f.frames > 300).map(score_of)
    }
}

fn set_away(s: &mut State, on: bool, now: i64) {
    if s.away && !on {
        s.back = now;
    }
    s.away = on;
}

/// L'heure de Windows, dans l'unité des images reçues : centaines de ns.
fn now() -> i64 {
    let mut t: FILETIME = unsafe { zeroed() };
    unsafe { GetSystemTimePreciseAsFileTime(&mut t) };
    ((t.dwHighDateTime as i64) << 32) | t.dwLowDateTime as i64
}

/// Programme, source, fenêtre de rendu.
type Key = (u32, u8, u64);

/// Le flux principal du jeu, selon ce que `weight` compte. Pour un même programme, DirectX passe
/// avant le noyau, qui compterait les mêmes images une deuxième fois. Entre deux programmes,
/// celui qui en a le plus : un lanceur en DirectX ne cache pas un jeu en OpenGL.
fn main_key(flows: &HashMap<Key, Flux>, least: u64, weight: impl Fn(&Flux) -> u64) -> Option<Key> {
    let best = |pid: u32, kernel: bool| flows.iter().filter(|((p, s, _), _)| *p == pid && (*s == 2) == kernel).map(|(k, f)| (*k, weight(f))).max_by_key(|x| x.1);
    let pids: BTreeSet<u32> = flows.keys().map(|k| k.0).collect();
    pids.into_iter().filter_map(|p| best(p, false).filter(|x| x.1 > least).or_else(|| best(p, true))).max_by_key(|x| x.1).map(|x| x.0)
}

fn pick_key(flows: &HashMap<Key, Flux>) -> Option<Key> {
    main_key(flows, 60, |f| f.frames)
}

fn pick(flows: &HashMap<Key, Flux>) -> Option<&Flux> {
    flows.get(&pick_key(flows)?)
}

fn score_of(f: &Flux) -> Score {
    let avg = f.frames as f64 / (f.total as f64 / 1e7);
    let slow = (f.frames / 100).max(1);
    let mut seen = 0u64;
    let mut low = avg;
    for (i, n) in f.bins.iter().enumerate().rev() {
        seen += *n as u64;
        if seen >= slow {
            low = 1000.0 / ((i as f64 + 0.5) / 10.0);
            break;
        }
    }
    let watched = (f.watched / 10_000_000) as u32;
    Score { avg: avg as f32, low: (low as f32).min(avg as f32), hitches: (watched >= 60).then_some(f.hitches), watched }
}

impl Drop for Fps {
    fn drop(&mut self) {
        let mut p = properties();
        unsafe { ControlTraceW(self.session, null(), p.as_mut_ptr() as _, EVENT_TRACE_CONTROL_STOP) };
        // Une image perdue en route laisse un trou qui ressemble à une saccade.
        let end = unsafe { &*(p.as_ptr() as *const EVENT_TRACE_PROPERTIES) };
        if end.EventsLost + end.RealTimeBuffersLost > 0 {
            crate::config::log(&format!("  mesure des images : {} images et {} paquets perdus", end.EventsLost, end.RealTimeBuffersLost));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Essai sans Windows réel : 60 images/s avec 2 % d'images lentes.
pub fn self_check() -> Score {
    *STATE.lock().unwrap() = Some(State { pids: vec![7], away: false, back: 0, flows: HashMap::new(), polled: Instant::now() });
    let mut t = 1_000_000i64;
    for i in 0..6000 {
        t += if i % 50 == 0 { 500_000 } else { 166_667 };
        record(7, 0, 1, t);
        record(8, 0, 1, t); // un autre programme : ignoré
    }
    let g = STATE.lock().unwrap();
    let s = score_of(pick(&g.as_ref().unwrap().flows).unwrap());
    drop(g);
    *STATE.lock().unwrap() = None;
    s
}

/// Minecraft : son lanceur dessine d'abord sa propre fenêtre avec DirectX, puis le jeu tourne en
/// OpenGL dans un autre programme. C'est lui qu'il faut compter. Un jeu DirectX, vu aussi par le
/// noyau, garde sa propre mesure.
pub fn launcher_check() -> bool {
    let fresh = || *STATE.lock().unwrap() = Some(State { pids: vec![7, 8], away: false, back: 0, flows: HashMap::new(), polled: Instant::now() });
    let main = || STATE.lock().unwrap().as_ref().and_then(|s| pick_key(&s.flows));
    let mut t = 1_000_000i64;
    fresh();
    for _ in 0..900 {
        t += 200_000;
        record(8, 1, 5, t);
    }
    let menu = main() == Some((8, 1, 5));
    for _ in 0..6000 {
        t += 166_667;
        record(7, 2, 0, t);
    }
    let game = main() == Some((7, 2, 0));
    fresh();
    for i in 0..6000 {
        t += 166_667;
        record(7, 0, 1, t);
        record(7, 2, 0, t + 1);
        if i % 3 == 0 {
            record(7, 2, 0, t + 2);
        }
    }
    let directx = main() == Some((7, 0, 1));
    *STATE.lock().unwrap() = None;
    menu && game && directx
}

/// Une minute et demie au lancement, dont une hors du jeu, puis dix minutes à 60 images par
/// seconde avec une image de 130 ms toutes les dix secondes, et trois allers-retours vers une
/// autre fenêtre. Seules les saccades du jeu comptent, et la moyenne reste intacte.
pub fn hitch_check() -> bool {
    *STATE.lock().unwrap() = Some(State { pids: vec![7], away: false, back: 0, flows: HashMap::new(), polled: Instant::now() });
    let mut t = 1_000_000i64;
    let play = |t: &mut i64, frames: i32, every: i32| {
        for i in 1..=frames {
            // Deux images lentes de suite : une seule saccade.
            *t += if every > 0 && i > 1 && i % every < 2 { 1_300_000 } else { 166_667 };
            record(7, 0, 1, *t);
        }
    };
    // Hors du jeu, il ralentit à 8 images par seconde. Windows livre la dernière seconde
    // après le retour, et le jeu se remet en route avec trois à-coups.
    let leave = |t: &mut i64, secs: i64| {
        set_away(STATE.lock().unwrap().as_mut().unwrap(), true, *t);
        (0..(secs - 1) * 8).for_each(|_| {
            *t += 1_250_000;
            record(7, 0, 1, *t);
        });
        set_away(STATE.lock().unwrap().as_mut().unwrap(), false, *t + 10_000_000);
        (0..8).for_each(|_| {
            *t += 1_250_000;
            record(7, 0, 1, *t);
        });
        for _ in 0..3 {
            *t += 3_000_000;
            record(7, 0, 1, *t);
            play(t, 80, 0);
        }
    };
    play(&mut t, 900, 0);
    leave(&mut t, 60);
    // Le monde se charge : quinze secondes de jeu seulement, ça ne compte pas encore.
    play(&mut t, 1200, 100);
    play(&mut t, 1800, 0);
    let before = pick(&STATE.lock().unwrap().as_ref().unwrap().flows).map_or(9, |f| f.hitches);
    for _ in 0..3 {
        play(&mut t, 12_000, 600);
        leave(&mut t, 30);
    }
    // Une image en retard sur les autres ne fait pas de faux trou.
    record(7, 0, 1, t - 5_000_000);
    play(&mut t, 600, 0);
    let mut g = STATE.lock().unwrap();
    let f = g.as_mut().unwrap().flows.get_mut(&(7, 0, 1)).unwrap();
    f.close_hitch();
    let s = score_of(f);
    let sorted = f.lengths == [0, 0, s.hitches.unwrap_or(0), 0];
    *g = None;
    before == 0 && s.hitches.is_some_and(|h| (58..=61).contains(&h)) && sorted && (s.avg - 58.0).abs() < 2.0 && (590..=640).contains(&s.watched)
}
