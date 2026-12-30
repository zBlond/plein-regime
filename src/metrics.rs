//! Qui utilise le PC : processeur, mémoire et carte graphique, par famille.

use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::ptr::null;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::Performance::*;
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

use crate::apps::{self, App, Running};
use crate::nvml::{Nvml, Reading};
use crate::win::{self, wide, CpuMeter, Mem};

/// À partir de là, une carte graphique ralentit souvent d'elle-même pour refroidir.
pub const TOO_HOT: f32 = 87.0;

/// Parts entre 0 et 1. Ce qui manque pour faire 1 est libre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Parts {
    pub game: f32,
    pub apps: f32,
    pub other: f32,
}
impl Parts {
    pub fn total(&self) -> f32 {
        (self.game + self.apps + self.other).min(1.0)
    }
    fn new(total: f32, game: f32, apps: f32) -> Parts {
        let game = game.max(0.0).min(total);
        let apps = apps.max(0.0).min(total - game);
        Parts { game, apps, other: (total - game - apps).max(0.0) }
    }
}

/// Le disque le plus occupé, et ce que lisent et écrivent tous les disques.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Disk {
    /// Part du temps où il travaille, entre 0 et 1.
    pub busy: f32,
    /// Octets par seconde.
    pub speed: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub mem: Mem,
    pub parts_mem: Parts,
    pub parts_cpu: Parts,
    pub parts_gpu: Option<Parts>,
    pub disk: Option<Disk>,
    /// Mémoire de la carte graphique : utilisée, totale.
    pub vram: Option<(u64, u64)>,
    pub heat: Option<f32>,
    pub apps: Vec<Running>,
    /// Fil du jeu le plus chargé : 1, il occupe un cœur entier.
    pub thread: Option<f32>,
    /// Pages relues sur le disque, par seconde.
    pub paging: Option<f32>,
    /// Watts et freins de la carte NVIDIA, pendant une partie.
    pub nvidia: Option<Reading>,
    /// Mémoire que le jeu demande, même si Windows n'a pas la place de tout garder.
    pub wanted: u64,
    /// Programmes les plus lourds, pendant une partie.
    pub heaviest: Vec<(String, u64)>,
}

// ───────────────────────── Carte graphique ─────────────────────────

#[derive(Clone, Debug, Default)]
pub struct Card {
    pub name: String,
    pub vram: u64,
}

/// La carte la plus puissante déclarée à Windows.
pub fn card() -> Option<Card> {
    let base = "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(base).ok()?;
    k.enum_keys()
        .flatten()
        .filter_map(|n| k.open_subkey(n).ok())
        .filter_map(|s| {
            let name: String = s.get_value("DriverDesc").ok()?;
            // Selon le pilote : 8 octets, ou 4 pour les vieilles cartes.
            let raw = |n: &str| s.get_raw_value(n).map(|v| v.bytes.to_vec()).unwrap_or_default();
            let vram = match (raw("HardwareInformation.qwMemorySize"), raw("HardwareInformation.MemorySize")) {
                (a, _) if a.len() >= 8 => u64::from_le_bytes(a[..8].try_into().unwrap_or_default()),
                (_, b) if b.len() >= 4 => u32::from_le_bytes(b[..4].try_into().unwrap_or_default()) as u64,
                _ => 0,
            };
            Some(Card { name, vram })
        })
        .max_by_key(|c| c.vram)
}

/// Compteurs de performance de Windows, ceux du gestionnaire des tâches.
struct GpuCounters {
    query: isize,
    engines: isize,
    memory: isize,
}

impl GpuCounters {
    fn open() -> Option<GpuCounters> {
        unsafe {
            let (mut q, mut e, mut m) = (0isize, 0isize, 0isize);
            if PdhOpenQueryW(null(), 0, &mut q) != 0 {
                return None;
            }
            let ok = PdhAddEnglishCounterW(q, wide("\\GPU Engine(*)\\Utilization Percentage").as_ptr(), 0, &mut e) == 0;
            if !ok {
                PdhCloseQuery(q);
                return None;
            }
            PdhAddEnglishCounterW(q, wide("\\GPU Adapter Memory(*)\\Dedicated Usage").as_ptr(), 0, &mut m);
            PdhCollectQueryData(q);
            Some(GpuCounters { query: q, engines: e, memory: m })
        }
    }

    /// (part par processus sur le moteur le plus chargé, mémoire utilisée)
    fn sample(&mut self) -> Option<(HashMap<u32, f32>, u64)> {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        let used = read(self.memory).iter().map(|(_, v)| *v as u64).max().unwrap_or(0);
        Some((busiest_engine(&read(self.engines)), used))
    }
}

impl Drop for GpuCounters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Toutes les valeurs d'un compteur, avec leur nom.
fn read(counter: isize) -> Vec<(String, f64)> {
    if counter == 0 {
        return vec![];
    }
    unsafe {
        let (mut bytes, mut n) = (0u32, 0u32);
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut n, std::ptr::null_mut()) != PDH_MORE_DATA {
            return vec![];
        }
        let mut buf = vec![0u64; bytes as usize / 8 + 64];
        bytes = (buf.len() * 8) as u32;
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut n, items) != 0 {
            return vec![];
        }
        (0..n as usize)
            .map(|i| &*items.add(i))
            .filter(|i| i.FmtValue.CStatus <= 1 && !i.szName.is_null())
            .map(|i| {
                let len = (0..512).take_while(|k| *i.szName.add(*k) != 0).count();
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(i.szName, len));
                (name, i.FmtValue.Anonymous.doubleValue)
            })
            .collect()
    }
}

/// Compteurs des disques. À part : un PC peut avoir les uns sans les autres.
struct DiskCounters {
    query: isize,
    idle: isize,
    bytes: isize,
}

impl DiskCounters {
    fn open() -> Option<DiskCounters> {
        let mut d = DiskCounters { query: 0, idle: 0, bytes: 0 };
        unsafe {
            if PdhOpenQueryW(null(), 0, &mut d.query) != 0 {
                return None;
            }
            // Refusé : `d` referme la demande en partant.
            if PdhAddEnglishCounterW(d.query, wide("\\PhysicalDisk(*)\\% Idle Time").as_ptr(), 0, &mut d.idle) != 0 {
                return None;
            }
            PdhAddEnglishCounterW(d.query, wide("\\PhysicalDisk(*)\\Disk Bytes/sec").as_ptr(), 0, &mut d.bytes);
            PdhCollectQueryData(d.query);
        }
        Some(d)
    }

    fn sample(&mut self) -> Option<Disk> {
        (unsafe { PdhCollectQueryData(self.query) } == 0).then_some(())?;
        busiest_disk(&read(self.idle), &read(self.bytes))
    }
}

impl Drop for DiskCounters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Noms types : « 0 C: », « 1 D: » et « _Total », la moyenne de tous.
fn busiest_disk(idle: &[(String, f64)], bytes: &[(String, f64)]) -> Option<Disk> {
    let one = |l: &'_ [(String, f64)]| l.iter().filter(|x| x.0 != "_Total").map(|x| x.1).collect::<Vec<_>>();
    let rest = one(idle).into_iter().min_by(f64::total_cmp)?;
    Some(Disk { busy: (1.0 - rest / 100.0).clamp(0.0, 1.0) as f32, speed: one(bytes).iter().sum() })
}

/// Comme le gestionnaire des tâches : une carte a plusieurs moteurs (3D, vidéo…),
/// on retient celui qui travaille le plus.
/// Nom type : `pid_1234_luid_0x0_0xB1F3_phys_0_eng_0_engtype_3D`
fn busiest_engine(items: &[(String, f64)]) -> HashMap<u32, f32> {
    let mut engines: HashMap<&str, HashMap<u32, f32>> = HashMap::new();
    for (name, v) in items {
        let Some(rest) = name.strip_prefix("pid_") else { continue };
        let Some((pid, engine)) = rest.split_once('_') else { continue };
        let Ok(pid) = pid.parse::<u32>() else { continue };
        *engines.entry(engine).or_default().entry(pid).or_default() += *v as f32 / 100.0;
    }
    engines
        .into_values()
        .max_by(|a, b| a.values().sum::<f32>().total_cmp(&b.values().sum::<f32>()))
        .unwrap_or_default()
}

/// Température en °C, lue auprès de Windows (toutes marques de cartes).
/// Les fonctions sont cherchées à l'exécution : absentes, la mesure est juste vide.
#[cfg_attr(feature = "demo", allow(dead_code))]
fn heat() -> Option<f32> {
    use std::sync::OnceLock;
    use windows_sys::Wdk::Graphics::Direct3D::*;
    type Enum = unsafe extern "system" fn(*mut D3DKMT_ENUMADAPTERS2) -> i32;
    type Query = unsafe extern "system" fn(*mut D3DKMT_QUERYADAPTERINFO) -> i32;
    type Close = unsafe extern "system" fn(*const D3DKMT_CLOSEADAPTER) -> i32;
    static API: OnceLock<Option<(Enum, Query, Close)>> = OnceLock::new();
    let (list_all, query, close) = (*API.get_or_init(|| unsafe {
        if win::proc_address("ntdll.dll", c"wine_get_version").is_some() {
            return None; // Windows simulé : fonctions déclarées mais absentes
        }
        Some((
            std::mem::transmute::<usize, Enum>(win::proc_address("gdi32.dll", c"D3DKMTEnumAdapters2")?),
            std::mem::transmute::<usize, Query>(win::proc_address("gdi32.dll", c"D3DKMTQueryAdapterInfo")?),
            std::mem::transmute::<usize, Close>(win::proc_address("gdi32.dll", c"D3DKMTCloseAdapter")?),
        ))
    }))?;
    unsafe {
        let mut list: [D3DKMT_ADAPTERINFO; 16] = zeroed();
        let mut e = D3DKMT_ENUMADAPTERS2 { NumAdapters: 16, pAdapters: list.as_mut_ptr() };
        if list_all(&mut e) < 0 {
            return None;
        }
        let mut best = 0u32;
        for a in &list[..(e.NumAdapters as usize).min(16)] {
            let mut d: D3DKMT_ADAPTER_PERFDATA = zeroed();
            let mut q = D3DKMT_QUERYADAPTERINFO {
                hAdapter: a.hAdapter,
                Type: KMTQAITYPE_ADAPTERPERFDATA,
                pPrivateDriverData: &mut d as *mut _ as _,
                PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
            };
            if query(&mut q) >= 0 {
                best = best.max(d.Temperature);
            }
            close(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
        }
        // Dixièmes de degré. Hors de cette plage, le pilote ne répond pas vraiment.
        (100..1300).contains(&best).then_some(best as f32 / 10.0)
    }
}

// ───────────────────────── Sonde ─────────────────────────

pub struct Probe {
    cpu: CpuMeter,
    before: HashMap<u32, u64>,
    when: Instant,
    cores: f64,
    gpu: Option<GpuCounters>,
    disk: Option<DiskCounters>,
    vram_total: u64,
    threads: HashMap<u32, u64>,
    pages: Option<u32>,
    /// Ouvert au début d'une partie, refermé à la fin.
    nvml: Option<Nvml>,
    in_game: bool,
}

impl Probe {
    pub fn new(card: &Option<Card>) -> Probe {
        let mut p = Probe {
            cpu: CpuMeter::default(),
            before: HashMap::new(),
            when: Instant::now(),
            cores: std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64),
            gpu: GpuCounters::open(),
            disk: DiskCounters::open(),
            vram_total: card.as_ref().map_or(0, |c| c.vram),
            threads: HashMap::new(),
            pages: win::pages_read(),
            nvml: None,
            in_game: false,
        };
        p.cpu.sample();
        p.before = win::usage().into_iter().map(|u| (u.pid, u.cpu)).collect();
        p
    }

    pub fn has_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    /// `game` : programmes du jeu en cours, vide si aucun.
    pub fn sample(&mut self, game: &[String], list: &[App]) -> Sample {
        let (usage, threads) = win::usage_and_threads(game);
        let mem = win::memory();
        let secs = self.when.elapsed().as_secs_f64().max(0.05);
        let span = secs * 1e7 * self.cores;
        self.when = Instant::now();
        let thread = threads
            .iter()
            .filter_map(|(id, t)| Some(t.saturating_sub(*self.threads.get(id)?) as f64 / (secs * 1e7)))
            .max_by(f64::total_cmp)
            .map(|v| v.min(1.0) as f32);
        self.threads = threads.into_iter().collect();
        let pages = win::pages_read();
        let paging = pages.zip(self.pages).map(|(a, b)| (a.wrapping_sub(b) as f64 / secs) as f32);
        self.pages = pages;
        if self.in_game == game.is_empty() {
            self.in_game = !game.is_empty();
            self.nvml = if self.in_game { Nvml::open() } else { None };
        }
        let nvidia = self.nvml.as_ref().map(|n| n.read());
        let heaviest = if self.in_game { heaviest(&usage, 10) } else { vec![] };

        #[derive(Clone, Copy, PartialEq)]
        enum Kind {
            Game,
            App,
            Other,
        }
        let kinds: HashMap<u32, Kind> = usage
            .iter()
            .map(|u| {
                let k = if game.iter().any(|g| g.eq_ignore_ascii_case(&u.name)) {
                    Kind::Game
                } else if list.iter().any(|a| a.owns(&u.name)) {
                    Kind::App
                } else {
                    Kind::Other
                };
                (u.pid, k)
            })
            .collect();
        let sum = |k: Kind, f: &dyn Fn(&win::Usage) -> f64| -> f64 {
            usage.iter().filter(|u| u.pid != 0 && kinds[&u.pid] == k).map(f).sum()
        };
        let ram = |u: &win::Usage| u.mem as f64 / mem.total.max(1) as f64;
        let wanted = sum(Kind::Game, &|u| u.wanted as f64) as u64;
        let cpu = |u: &win::Usage| {
            self.before.get(&u.pid).map_or(0.0, |b| u.cpu.saturating_sub(*b) as f64 / span)
        };
        // Pour le jeu, on compte aussi ce qu'il échange avec la carte graphique : sinon
        // ces gigaoctets passeraient pour ceux de Windows.
        let all = |u: &win::Usage| u.whole as f64 / mem.total.max(1) as f64;
        let parts_mem = Parts::new(mem.used_ratio(), sum(Kind::Game, &all) as f32, sum(Kind::App, &ram) as f32);
        let total_cpu = self.cpu.sample();
        let parts_cpu = Parts::new(total_cpu, sum(Kind::Game, &cpu) as f32, sum(Kind::App, &cpu) as f32);
        self.before = usage.iter().map(|u| (u.pid, u.cpu)).collect();

        let g = self.gpu.as_mut().and_then(|g| g.sample());
        let parts_gpu = g.as_ref().map(|(by, _)| {
            let of = |k: Kind| -> f32 { by.iter().filter(|(p, _)| kinds.get(p) == Some(&k)).map(|(_, v)| v).sum() };
            Parts::new(by.values().sum::<f32>().min(1.0), of(Kind::Game), of(Kind::App))
        });
        let vram = g.map(|(_, used)| used).filter(|u| *u > 0 && self.vram_total > 0).map(|u| (u, self.vram_total));
        let disk = self.disk.as_mut().and_then(DiskCounters::sample);
        // Fausses valeurs graphiques, seulement pour les captures d'écran de test.
        #[cfg(feature = "demo")]
        let (mem, parts_mem, parts_cpu, parts_gpu, vram, heat, disk) = {
            let t = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 600_000) as f32 / 9000.0;
            let _ = (parts_mem, parts_cpu, parts_gpu, vram, disk);
            let j = if game.is_empty() { 0.0 } else { 0.33 };
            let m = Mem { total: 17_000_000_000, free: 4_300_000_000, promised: 12_000_000_000 };
            (m, Parts { game: j, apps: 0.27, other: 0.2 }, Parts { game: j, apps: 0.11 + 0.06 * t.sin(), other: 0.12 + 0.05 * (t * 3.1).cos() },
             Some(Parts { game: j * 1.9, apps: 0.09 + 0.05 * (t * 2.0).sin(), other: 0.03 }), Some((3_400_000_000u64, 6_442_450_944u64)), Some(63.0 + 4.0 * t.sin()),
             Some(Disk { busy: (0.16 + 0.14 * (t * 5.0).sin() + 0.12 * (t * 2.3).cos()).max(0.02), speed: 41e6 * (1.2 + (t * 5.0).sin()) as f64 }))
        };
        #[cfg(not(feature = "demo"))]
        let heat = heat();
        Sample { mem, parts_mem, parts_cpu, parts_gpu, disk, vram, heat, apps: apps::running(list, &usage), thread, paging, nvidia, wanted, heaviest }
    }
}

/// Les programmes qui prennent le plus de mémoire, réunis par nom.
pub fn heaviest(usage: &[win::Usage], n: usize) -> Vec<(String, u64)> {
    let mut by: HashMap<&str, u64> = HashMap::new();
    for u in usage.iter().filter(|u| u.pid != 0) {
        *by.entry(&u.name).or_default() += u.mem;
    }
    let mut v: Vec<(String, u64)> = by.into_iter().map(|(n, m)| (n.to_string(), m)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

/// Moyenne des parts sur une partie.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mean {
    sum: [Parts; 3],
    n: [u32; 3],
}
impl Mean {
    pub fn add(&mut self, s: &Sample) {
        for (i, p) in [Some(s.parts_mem), Some(s.parts_cpu), s.parts_gpu].into_iter().enumerate() {
            if let Some(p) = p {
                let t = &mut self.sum[i];
                *t = Parts { game: t.game + p.game, apps: t.apps + p.apps, other: t.other + p.other };
                self.n[i] += 1;
            }
        }
    }
    pub fn get(&self) -> [Option<Parts>; 3] {
        std::array::from_fn(|i| {
            let (s, n) = (self.sum[i], self.n[i] as f32);
            (n > 0.0).then(|| Parts { game: s.game / n, apps: s.apps / n, other: s.other / n })
        })
    }
}

/// Vérifie la lecture des noms de moteurs graphiques.
pub fn self_check() -> bool {
    let it = |n: &str, v| (n.to_string(), v);
    let m = busiest_engine(&[
        it("pid_10_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 60.0),
        it("pid_11_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 15.0),
        it("pid_11_luid_0x0_0x1_phys_0_eng_5_engtype_VideoDecode", 40.0),
        it("autre", 99.0),
    ]);
    let d = busiest_disk(&[it("0 C:", 25.0), it("1 D:", 90.0), it("_Total", 57.5)], &[it("0 C:", 3e6), it("1 D:", 1e6), it("_Total", 4e6)]);
    let disks = d == Some(Disk { busy: 0.75, speed: 4e6 }) && busiest_disk(&[], &[]).is_none();
    disks && m.len() == 2 && (m[&10] - 0.6).abs() < 1e-3 && (m[&11] - 0.15).abs() < 1e-3
}
