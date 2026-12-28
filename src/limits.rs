//! Ce qui a freiné une partie, et le réglage à changer.
//!
//! On compte pendant la partie combien de temps chaque élément est resté à fond.
//! À la fin, le premier qui bloquait vraiment est désigné, du plus gênant au
//! plus normal : chaleur, mémoire, mémoire vidéo, plafond d'images, carte
//! graphique, processeur.

use crate::langue::{fixe, mot};
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::engine::gb;
use crate::fps::Score;
use crate::history::Play;
use crate::laptop::{self, Power, Seen};
use crate::metrics::Sample;
use crate::ram;
use crate::trace::Trace;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Cause {
    Heat,
    Memory,
    VideoMemory,
    /// Le jeu tient son plafond d'images : rien ne le freine.
    Cap,
    /// Carte graphique à fond, mais bridée en watts par le mode du portable.
    Watts,
    Graphics,
    Processor,
    #[default]
    Game,
}

impl Cause {
    /// Pour la colonne de l'historique.
    pub fn label(self) -> &'static str {
        match self {
            Cause::Heat => mot("Chaleur", "Heat"),
            Cause::Memory => mot("Mémoire", "Memory"),
            Cause::VideoMemory => mot("Mémoire vidéo", "Video memory"),
            Cause::Cap => mot("Aucun", "None"),
            Cause::Watts => mot("Carte bridée", "Card limited"),
            Cause::Graphics => mot("Carte graphique", "Graphics card"),
            Cause::Processor => mot("Processeur", "Processor"),
            Cause::Game => mot("Le jeu", "The game"),
        }
    }
    /// Suite de « Freinée par… ». Vide si rien n'a freiné.
    pub fn by(self) -> &'static str {
        match self {
            Cause::Heat => mot("la chaleur", "heat"),
            Cause::Memory => mot("la mémoire", "memory"),
            Cause::VideoMemory => mot("la mémoire vidéo", "video memory"),
            Cause::Watts => mot("une carte graphique bridée", "a limited graphics card"),
            Cause::Graphics => mot("la carte graphique", "the graphics card"),
            Cause::Processor => mot("le processeur", "the processor"),
            Cause::Cap | Cause::Game => "",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limit {
    pub cause: Cause,
    pub why: String,
    pub todo: String,
    /// Navigateur resté ouvert sur une question : on propose de le fermer d'office.
    pub browser: String,
    /// Clé et nom de l'appli à fermer d'après le conseil.
    pub app: Option<(String, String)>,
}

/// Une grandeur suivie : sa moyenne, et la part du temps passée à fond.
#[derive(Clone, Copy, Debug, Default)]
struct Gauge {
    n: u32,
    sum: f64,
    full: u32,
}
impl Gauge {
    fn add(&mut self, v: Option<f32>, full: f32) {
        if let Some(v) = v {
            self.n += 1;
            self.sum += v as f64;
            self.full += (v >= full) as u32;
        }
    }
    fn mean(&self) -> Option<f32> {
        (self.n > 0).then(|| (self.sum / self.n as f64) as f32)
    }
    fn share(&self) -> f32 {
        if self.n == 0 { 0.0 } else { self.full as f32 / self.n as f32 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tally {
    memory: Gauge,
    paging: Gauge,
    video: Gauge,
    graphics: Gauge,
    processor: Gauge,
    thread: Gauge,
    heat: Gauge,
    hot: Gauge,
    capped: Gauge,
    limit: Gauge,
    /// Applis restées ouvertes, par clé : nom et mémoire cumulée, pour nommer la plus lourde.
    apps: HashMap<String, (String, u64)>,
    total: u64,
    /// Mémoire demandée par le jeu, au plus haut.
    wanted: u64,
    /// Mémoire au plus plein, et qui la prenait à ce moment-là.
    peak: (f32, Vec<(String, u64)>),
}

/// Ce qu'il faut savoir en plus des mesures.
pub struct Facts<'a> {
    pub id: &'a str,
    pub card: &'a str,
    pub fps: Option<Score>,
    /// Fréquence de l'écran.
    pub hz: u32,
    /// Watts vus lors des parties précédentes.
    pub seen: Seen,
    /// Navigateur resté ouvert sur une question au moment du boost.
    pub stuck: &'a str,
    pub trace: Option<&'a Trace>,
    /// Il reste quelque chose à couper dans la page Windows.
    pub lighten: bool,
}

/// Des à-coups : les pires moments sont loin de la moyenne.
fn jerky(fps: Option<Score>) -> bool {
    fps.is_none_or(|s| s.low < s.avg * 0.62)
}

/// Le jeu réserve à lui seul presque toute la mémoire du PC, ou davantage.
fn too_big(wanted: u64, total: u64) -> bool {
    wanted > total / 10 * 9
}

/// La mémoire freine aussi sans être pleine tout le temps : quand le jeu en réserve plus que
/// le PC n'en a, ou quand les saccades suivent ses débordements.
fn strained(mean: f32, wanted: u64, total: u64, trace: Option<&Trace>) -> bool {
    mean > 0.80 && (too_big(wanted, total) || trace.is_some_and(|t| t.choked().is_some()))
}

/// Pourquoi la mémoire est en cause.
fn memory_story(mean: f32, disk: bool, wanted: u64, total: u64, trace: Option<&Trace>) -> String {
    let pc = mean * 100.0;
    let mut why = if disk {
        dire!("Ta mémoire était pleine à {pc:.0} % : Windows relisait le disque en pleine partie, d'où les saccades.", "Your memory was {pc:.0} % full: Windows was reading the disk during the session, hence the stutter.")
    } else {
        dire!("Ta mémoire était pleine à {pc:.0} %.", "Your memory was {pc:.0} % full.")
    };
    // Ce que le jeu réserve peut dépasser la mémoire du PC : on dit alors où ça va.
    if wanted > total {
        why += &dire!(" Le jeu en réserve {}, plus que les {} du PC : le reste va sur le disque, bien plus lent.", " The game reserves {}, more than the {} in the PC: the rest goes to the disk, much slower.", gb(wanted), gb(total));
    } else if wanted > total / 2 {
        why += &dire!(" Le jeu en réserve {} sur les {} du PC.", " The game reserves {} of the {} in the PC.", gb(wanted), gb(total));
    }
    if let Some((full, calm)) = trace.and_then(|t| t.choked()) {
        why += &dire!(" Au-dessus de 95 %, tu avais {full:.0} saccades par minute, contre {calm:.0} en dessous de 90 %.", " Above 95 %, you had {full:.0} stutters per minute, against {calm:.0} below 90 %.");
    }
    why
}

/// Ce qui aide quand la mémoire manque. `first` : l'appli à fermer, si une seule en prend
/// beaucoup. `lighten` : il reste à couper dans la page Windows.
fn memory_cure(first: Option<String>, lighten: bool, wanted: u64, total: u64) -> String {
    let mut l: Vec<String> = first.into_iter().collect();
    if l.is_empty() && lighten {
        l.push(mot(LIGHTEN.0, LIGHTEN.1).into());
    }
    if too_big(wanted, total) {
        l.push(mot("Dans le jeu, baisse la qualité graphique d'un cran.", "In the game, lower the graphics quality by one step.").into());
    }
    if total < 9 << 30 {
        l.push(ram::remedy());
    }
    if l.is_empty() {
        l.push(mot("Ferme ce que tu peux avant de jouer.", "Close what you can before playing.").into());
    }
    l.join(" ")
}

const LIGHTEN: (&str, &str) = ("Allège ce qui tourne en fond dans la page Windows.", "Lighten what runs in the background on the Windows page.");

impl Limit {
    /// Rien n'est à changer : seul « Fermer » a un sens.
    pub fn settled(&self) -> bool {
        self.todo.starts_with("Rien à changer") || self.todo.starts_with("Nothing to change")
    }
    /// Le conseil renvoie-t-il à la page Windows ?
    pub fn lightens(&self) -> bool {
        self.todo.contains(LIGHTEN.0) || self.todo.contains(LIGHTEN.1)
    }
}

/// Avant la 2.12, une mémoire trop petite pour le jeu passait inaperçue si elle n'était pas
/// pleine plus de la moitié du temps. Ces parties sont rejugées avec ce qu'on en a gardé.
pub fn revise(p: &mut Play, total: u64, lighten: &dyn Fn() -> bool) {
    let (Some(l), Some(t)) = (&mut p.limit, &p.trace) else { return };
    let mean = t.mean_memory();
    if matches!(l.cause, Cause::Game | Cause::Cap) && jerky(p.fps) && strained(mean, p.wanted, total, Some(t)) {
        let todo = memory_cure(None, lighten(), p.wanted, total);
        *l = Limit { cause: Cause::Memory, why: memory_story(mean, false, p.wanted, total, Some(t)), todo, ..Default::default() };
    }
}

impl Tally {
    pub fn add(&mut self, s: &Sample) {
        self.memory.add(Some(s.mem.used_ratio()), 0.90);
        self.paging.add(s.paging, 400.0);
        self.video.add(s.vram.map(|(u, t)| u as f32 / t.max(1) as f32), 0.95);
        self.graphics.add(s.parts_gpu.map(|p| p.total()), 0.92);
        self.processor.add(Some(s.parts_cpu.total()), 0.88);
        self.thread.add(s.thread, 0.88);
        self.heat.add(s.heat, 87.0);
        self.hot.add(s.nvidia.map(|n| n.hot as u8 as f32), 1.0);
        self.capped.add(s.nvidia.map(|n| n.capped as u8 as f32), 1.0);
        self.limit.add(s.nvidia.and_then(|n| n.limit), f32::MAX);
        for a in &s.apps {
            self.apps.entry(a.key.clone()).or_insert_with(|| (a.label.clone(), 0)).1 += a.memory;
        }
        self.total = s.mem.total;
        self.wanted = self.wanted.max(s.wanted);
        if s.mem.used_ratio() > self.peak.0 && !s.heaviest.is_empty() {
            self.peak = (s.mem.used_ratio(), s.heaviest.clone());
        }
    }

    /// Pour le journal : qui remplissait la mémoire au pire moment.
    pub fn memory_line(&self) -> Option<String> {
        let l: Vec<String> = self.peak.1.iter().map(|(n, m)| format!("{n} {}", gb(*m))).collect();
        (!l.is_empty()).then(|| format!("mémoire à {:.0} % au plus plein, le jeu en réserve {} : {}", self.peak.0 * 100.0, gb(self.wanted), l.join(", ")))
    }

    pub fn wanted(&self) -> u64 {
        self.wanted
    }

    pub fn watts(&self) -> Option<f32> {
        self.limit.mean()
    }

    /// Rien si la partie a été trop courte pour juger.
    pub fn verdict(&self, f: &Facts) -> Option<Limit> {
        if self.memory.n < 6 {
            return None;
        }
        let pc = |v: Option<f32>| format!("{:.0} %", v.unwrap_or(0.0) * 100.0);
        let say = |cause, why: String, todo: String| Some(Limit { cause, why, todo, ..Default::default() });
        let jerky = jerky(f.fps);

        // Le pilote sait mieux que nous quand la chaleur freine la carte.
        let heat = if self.hot.n > 0 { self.hot.share() } else { self.heat.share() };
        if heat > 0.15 {
            let t = self.heat.mean().map_or(String::new(), |t| dire!(", {t:.0} °C en moyenne", ", {t:.0} °C on average"));
            return say(
                Cause::Heat,
                dire!("La carte graphique a ralenti à cause de la chaleur{t}.", "The graphics card slowed down because of heat{t}."),
                mot("Surélève le PC, dégage ses aérations et limite le jeu à 60 images par seconde.", "Raise the PC, clear its vents and limit the game to 60 frames per second.").into(),
            );
        }

        let mean = self.memory.mean().unwrap_or(0.0);
        let full = self.memory.share() > 0.5 && (jerky || self.paging.share() > 0.3);
        if full || jerky && strained(mean, self.wanted, self.total, f.trace) {
            let why = memory_story(mean, self.paging.share() > 0.2, self.wanted, self.total, f.trace);
            let worst = self.apps.iter().max_by_key(|a| a.1 .1).filter(|a| a.1 .1 / self.memory.n as u64 > 200 << 20);
            let heavy = worst.map(|(_, (n, m))| (fixe(n), m / self.memory.n as u64));
            let kept = heavy.filter(|h| !f.stuck.is_empty() && h.0 == f.stuck);
            let first = heavy.map(|(n, m)| {
                if kept.is_some() {
                    dire!("{n} posait une question et est resté ouvert : {} perdus.", "{n} was asking a question and stayed open: {} lost.", gb(m))
                } else {
                    dire!("Ferme {n} avant de jouer : {} repris.", "Close {n} before playing: {} back.", gb(m))
                }
            });
            let todo = memory_cure(first, f.lighten, self.wanted, self.total);
            let browser = kept.map_or(String::new(), |k| k.0.to_string());
            let app = worst.map(|(k, (n, _))| (k.clone(), n.clone()));
            return Some(Limit { cause: Cause::Memory, why, todo, browser, app });
        }

        if self.video.share() > 0.4 {
            return say(
                Cause::VideoMemory,
                dire!("La mémoire de la carte graphique était pleine à {}.", "The graphics card memory was {} full.", pc(self.video.mean())),
                mot("Baisse la qualité des textures d'un cran.", "Lower the texture quality by one step.").into(),
            );
        }

        let cap = f.fps.and_then(|s| {
            // Tout près du plafond, quelques à-coups n'y changent rien.
            let near = |c: f32| {
                let gap = if c > 0.0 { (s.avg / c - 1.0).abs() } else { 1.0 };
                (gap < 0.015 && s.low > c * 0.5) || (gap < 0.04 && s.low > c * 0.72)
            };
            [f.hz as f32, 30.0, 45.0, 60.0, 90.0, 120.0, 144.0, 165.0, 240.0].into_iter().find(|c| near(*c))
        });
        if let (Some(c), true) = (cap, self.graphics.share() < 0.5) {
            let more = f.hz as f32 > c + 10.0;
            return say(
                Cause::Cap,
                dire!("Rien ne l'a freinée : le jeu tient son plafond de {c:.0} images par seconde.", "Nothing held it back: the game holds its cap of {c:.0} frames per second."),
                if more { dire!("Ton écran monte à {} Hz : augmente la limite d'images dans le jeu.", "Your screen goes up to {} Hz: raise the frame limit in the game.", f.hz) } else { mot("Rien à changer.", "Nothing to change.").into() },
            );
        }

        // Même les pires moments suivent l'écran : ce qui freine ne se voit pas.
        let smooth = f.fps.is_some_and(|s| f.hz >= 50 && s.low >= f.hz as f32 * 0.95);
        let nothing = || dire!("Rien à changer : même tes pires moments suivent les {} Hz de ton écran.", "Nothing to change: even your worst moments keep up with your {} Hz screen.", f.hz);
        if self.graphics.share() > 0.45 {
            if let (Some(l), true) = (self.limit.mean(), self.capped.share() > 0.4) {
                let how = laptop::tip().unwrap_or(mot("appli du constructeur", "the maker's app"));
                match laptop::power(l, f.card, f.seen) {
                    Some(Power::Held) => {
                        return say(
                            Cause::Watts,
                            dire!("La carte graphique était à fond, mais bridée à {l:.0} W. Elle monte à {:.0} W sur ce PC.", "The graphics card was at full load, but limited to {l:.0} W. It goes up to {:.0} W on this PC.", f.seen.best),
                            dire!("Branche le PC et passe en mode Performance : {how}.", "Plug in the PC and switch to Performance mode: {how}."),
                        );
                    }
                    Some(Power::Maybe) => {
                        let u = laptop::usual_watts(f.card).unwrap_or(l);
                        return say(
                            Cause::Graphics,
                            dire!("La carte graphique était à fond, limitée à {l:.0} W. Ce modèle monte souvent à {u:.0} W.", "The graphics card was at full load, limited to {l:.0} W. This model often goes up to {u:.0} W."),
                            dire!("Essaie le mode Performance : {how}. S'il est déjà actif, c'est le maximum de ce PC. {}", "Try Performance mode: {how}. If it is already on, this is the most this PC can do. {}", for_graphics(f)),
                        );
                    }
                    _ => {}
                }
            }
            return say(
                Cause::Graphics,
                dire!("La carte graphique était à fond {} du temps.", "The graphics card was at full load {} of the time.", pc(Some(self.graphics.share()))),
                if smooth { nothing() } else { for_graphics(f).into() },
            );
        }

        if self.thread.share() > 0.35 || self.processor.share() > 0.35 {
            let g = self.graphics.mean().map_or(String::new(), |g| dire!(" : la carte graphique l'attendait, à {:.0} %", ": the graphics card was waiting for it, at {:.0} %", g * 100.0));
            return say(Cause::Processor, dire!("Le processeur était à fond{g}.", "The processor was at full load{g}."), if smooth { nothing() } else { for_processor(f).into() });
        }
        // Sans mesure de la carte graphique, on ne conclut pas.
        self.graphics.mean()?;
        say(
            Cause::Game,
            mot("Ni la carte graphique ni le processeur n'étaient à fond.", "Neither the graphics card nor the processor was at full load.").into(),
            mot("Rien à régler sur le PC. Regarde la limite d'images dans le jeu ; sinon, c'est le réseau ou le jeu lui-même.", "Nothing to change on the PC. Check the frame limit in the game; otherwise it is the network or the game itself.").into(),
        )
    }
}

fn for_graphics(f: &Facts) -> &'static str {
    match f.id {
        "wuwa" if f.card.contains("RTX") => mot("Dans le jeu, mets le DLSS sur Performance.", "In the game, set DLSS to Performance."),
        "valorant" => mot("Dans le jeu, coupe l'anticrénelage et baisse la qualité des matériaux.", "In the game, turn off anti-aliasing and lower the material quality."),
        "roblox" => mot("Dans le jeu, passe le mode graphique en manuel et baisse-le de deux crans.", "In the game, set the graphics mode to manual and lower it by two steps."),
        "tlauncher" => mot("Dans le jeu, baisse la distance de rendu à 8.", "In the game, lower the render distance to 8."),
        _ => mot("Dans le jeu, mets la mise à l'échelle (DLSS, FSR ou XeSS) sur Performance.", "In the game, set upscaling (DLSS, FSR or XeSS) to Performance."),
    }
}

fn for_processor(f: &Facts) -> &'static str {
    match f.id {
        "valorant" => mot("Dans le jeu, active le rendu multithread.", "In the game, turn on multithreaded rendering."),
        "roblox" => mot("Ferme le navigateur : ce jeu dépend d'un seul cœur.", "Close the browser: this game depends on a single core."),
        "tlauncher" => mot("Installe Sodium et baisse la distance de simulation à 5.", "Install Sodium and lower the simulation distance to 5."),
        _ => mot("Dans le jeu, baisse la distance d'affichage, la foule et les ombres.", "In the game, lower the view distance, crowds and shadows."),
    }
}

pub fn self_check() -> bool {
    use crate::metrics::Parts;
    use crate::nvml::Reading;
    use crate::win::Mem;
    let part = |v| Parts { game: v, apps: 0.0, other: 0.0 };
    let run = |id: &str, mem: f32, gpu: f32, cpu: f32, thread: f32, fps: (f32, f32), nv: Option<Reading>, vram: f32| {
        let mut t = Tally::default();
        let total = 8u64 << 30;
        let s = Sample {
            mem: Mem { total, free: (total as f64 * (1.0 - mem as f64)) as u64, promised: 0 },
            parts_cpu: part(cpu),
            parts_gpu: Some(part(gpu)),
            thread: Some(thread),
            vram: Some(((vram * 6000.0) as u64, 6000)),
            heat: Some(64.0),
            nvidia: nv,
            ..Default::default()
        };
        (0..20).for_each(|_| t.add(&s));
        let f = Facts { id, card: "NVIDIA GeForce RTX 3060 Laptop GPU", fps: Some(Score { avg: fps.0, low: fps.1, ..Default::default() }), hz: 144, seen: Seen { best: 80.0, plays: 1 }, stuck: "", trace: None, lighten: true };
        t.verdict(&f).map(|l| l.cause)
    };
    // Brave est resté ouvert sur une question : il est nommé, et le bouton proposé.
    let mut t = Tally::default();
    let brave = crate::apps::Running { key: "brave".into(), label: "Brave".into(), memory: 600 << 20, pids: vec![] };
    let s = Sample { mem: Mem { total: 8 << 30, free: 300 << 20, promised: 0 }, apps: vec![brave], ..Default::default() };
    (0..20).for_each(|_| t.add(&s));
    let mut f = Facts { id: "wuwa", card: "", fps: None, hz: 144, seen: Seen::default(), stuck: "Brave", trace: None, lighten: true };
    let kept = t.verdict(&f).unwrap_or_default();
    f.stuck = "";
    let free = t.verdict(&f).unwrap_or_default();
    let named = kept.browser == "Brave" && kept.todo.starts_with("Brave posait une question") && free.browser.is_empty() && free.todo.starts_with("Ferme Brave");
    let nv = |hot, capped, limit| Some(Reading { hot, capped, watts: Some(limit), limit: Some(limit) });
    // Une vraie partie du 25/12 : le jeu réserve 9,3 Go sur un PC de 8, mémoire à 88 %. Elle
    // avait été jugée « rien à régler ». La même, notée avant, est rejugée.
    let mut t = Tally::default();
    let s = Sample { mem: Mem { total: 8 << 30, free: 960 << 20, promised: 0 }, wanted: 95 << 27, parts_gpu: Some(part(0.47)), ..Default::default() };
    (0..20).for_each(|_| t.add(&s));
    let big = Some(Score { avg: 43.4, low: 20.8, ..Default::default() });
    let f = Facts { id: "wuwa", card: "", fps: big, hz: 75, seen: Seen::default(), stuck: "", trace: None, lighten: false };
    let small = t.verdict(&f).is_some_and(|l| l.cause == Cause::Memory && l.todo.starts_with("Dans le jeu") && !l.lightens());
    let trace = Trace { step: 40, fps: vec![43; 80], low: vec![21; 80], memory: vec![88; 80], heat: vec![60; 80], hitches: vec![4; 80], away: vec![0; 80] };
    let old = |wanted, cause| {
        let mut p = Play { fps: big, wanted, limit: Some(Limit { cause, ..Default::default() }), trace: Some(trace.clone()), ..Default::default() };
        revise(&mut p, 8 << 30, &|| true);
        p.limit.map(|l| l.cause)
    };
    let again = old(95 << 27, Cause::Game) == Some(Cause::Memory) && old(4 << 30, Cause::Game) == Some(Cause::Game) && old(95 << 27, Cause::Processor) == Some(Cause::Processor);
    // La première ligne est une vraie partie : 8 Go, mémoire pleine à 93 %.
    named
        && small
        && again
        && run("wuwa", 0.60, 0.60, 0.30, 0.5, (29.9, 6.1), None, 0.4) == Some(Cause::Game)
        && run("wuwa", 0.93, 0.72, 0.36, 0.5, (54.6, 25.7), None, 0.7) == Some(Cause::Memory)
        && run("wuwa", 0.70, 0.97, 0.40, 0.6, (47.0, 35.0), nv(false, true, 60.0), 0.7) == Some(Cause::Watts)
        && run("wuwa", 0.70, 0.97, 0.40, 0.6, (47.0, 35.0), nv(false, true, 80.0), 0.7) == Some(Cause::Graphics)
        && run("wuwa", 0.70, 0.97, 0.40, 0.6, (47.0, 35.0), nv(false, true, 115.0), 0.7) == Some(Cause::Graphics)
        && run("x", 0.70, 0.97, 0.40, 0.6, (47.0, 35.0), nv(true, false, 115.0), 0.7) == Some(Cause::Heat)
        && run("valorant", 0.60, 0.55, 0.50, 0.97, (190.0, 120.0), None, 0.4) == Some(Cause::Processor)
        && run("x", 0.60, 0.60, 0.30, 0.5, (59.8, 56.0), None, 0.4) == Some(Cause::Cap)
        && run("x", 0.60, 0.60, 0.30, 0.5, (71.0, 50.0), None, 0.99) == Some(Cause::VideoMemory)
        && run("x", 0.60, 0.60, 0.30, 0.5, (71.0, 50.0), None, 0.4) == Some(Cause::Game)
}
