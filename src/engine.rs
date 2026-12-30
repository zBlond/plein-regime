//! Le cœur : appliquer les optimisations, surveiller la partie, tout remettre.
//!
//! Règle d'or : on note l'ancienne valeur dans `session.json` AVANT de changer
//! quoi que ce soit. Si l'appli ou le PC s'arrête brutalement, le prochain
//! démarrage relit ce fichier et rétablit tout.

use crate::langue::{anglais, fixe, mot};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
use winreg::enums::*;
use winreg::{RegKey, RegValue};

use crate::apps::{self, App};
use crate::config::{data_dir, load_json, log, save_json, Config, Profile};
use crate::fps::{self, Fps};
use crate::trace::{Moment, Recorder};
use crate::games::{Game, Store};
use crate::history::{self, Play, Setup};
use crate::laptop;
use crate::limits::{Facts, Tally};
use crate::metrics::{self, Card, Mean, Parts, Probe, Sample};
use crate::tidy;
use crate::overlay::{self, Measure, Overlay, Reading, Shown};
use crate::ram;
use crate::sound::{self, Sound};
use crate::win::{self, Mode};

// ───────────────────────── Journal de restauration ─────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RegBackup {
    path: String,
    name: String,
    /// Type et octets d'origine. Vide : la valeur n'existait pas.
    old: Option<(u32, Vec<u8>)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Slowed {
    pid: u32,
    name: String,
    priority: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub game: String,
    power_before: Option<String>,
    power_created: Option<String>,
    registry: Vec<RegBackup>,
    animations_before: Option<bool>,
    services: Vec<String>,
    slowed: Vec<Slowed>,
    /// Programmes passés après le jeu pour la mémoire. `priority` : leur valeur d'avant.
    hinted: Vec<Slowed>,
    screens: bool,
    toasts: bool,
    /// Applis qui étaient près de l'horloge : elles y reviennent seules, sans fenêtre.
    reopen: Vec<Closed>,
    /// Les autres restent fermées : une fenêtre qui surgit à la fin gêne. Elles sont proposées.
    later: Vec<Closed>,
}

/// Une appli fermée pour la partie, et de quoi la rouvrir.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Closed {
    pub label: String,
    names: Vec<String>,
    path: String,
    args: String,
}

impl Closed {
    /// Déjà rouverte à la main : la relancer ouvrirait une deuxième fenêtre.
    fn gone(&self) -> bool {
        !win::running(&self.names)
    }
    pub fn reopen(&self) {
        if self.gone() {
            win::launch(&self.path, &self.args);
        }
    }
}

const SESSION: &str = "session.json";
/// Sur l'échelle de Windows, de 1 (très bas) à 5 (normal).
const LOW_MEMORY_PRIORITY: u32 = 2;
const NORMAL_MEMORY_PRIORITY: u32 = 5;

impl Session {
    pub fn pending() -> Option<Session> {
        load_json(SESSION)
    }
    fn save(&self) -> bool {
        save_json(SESSION, self)
    }
}

// ───────────────────────── État partagé avec l'interface ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done,
    /// Rien à faire, ou volontairement laissé de côté.
    Skipped,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub outcome: Outcome,
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Phase {
    #[default]
    Idle,
    Boosting,
    /// Boost appliqué, on attend que le jeu démarre.
    Waiting,
    Playing,
    Restoring,
}

/// Résumé affiché à la fin d'une partie.
#[derive(Clone, Debug)]
pub struct Summary {
    pub play: Play,
    pub played: bool,
    /// Partie suivie d'elle-même : un mot suffit, sans ouvrir de bilan.
    pub quiet: bool,
    pub message: String,
    /// Applis fermées pour la partie, et restées fermées.
    pub closed: Vec<Closed>,
}

#[derive(Default)]
pub struct Status {
    pub phase: Phase,
    /// Le jeu vient de se fermer : le boost va s'arrêter.
    pub leaving: bool,
    pub game: String,
    pub id: String,
    /// Partie sans boost, suivie d'elle-même : on mesure sans rien changer, l'appli reste
    /// libre, et un boost peut prendre la place.
    pub quiet: bool,
    pub lines: Vec<Line>,
    pub since: Option<Instant>,
    pub free_before: u64,
    pub free_after: u64,
    pub fps: Option<f32>,
    /// Le jeu est derrière une autre fenêtre : ces moments ne comptent pas dans le bilan.
    pub away: bool,
    pub ending: Option<Summary>,
}

/// Mesures en direct, partagées avec l'interface.
#[derive(Default)]
pub struct Live {
    pub sample: Sample,
    /// Température de la carte graphique, avec l'heure de la mesure.
    pub series: VecDeque<(Instant, f32)>,
    /// Mémoire, processeur, carte graphique et disque : le jeu, les applis et le reste. Du
    /// disque, on ne connaît que le total : il est rangé dans le reste.
    pub flow: VecDeque<Tick>,
    pub card: Option<Card>,
    pub ready: bool,
    /// Dernière image dessinée : fenêtre réduite, on ralentit les mesures.
    pub seen: Option<Instant>,
    mean: Mean,
    hottest: Option<f32>,
    tally: Tally,
    trace: Recorder,
    /// Navigateur resté ouvert parce qu'il posait une question.
    stuck: String,
}

/// Une mesure de la courbe en direct.
#[derive(Clone, Copy)]
pub struct Tick {
    pub at: Instant,
    pub parts: [Option<Parts>; 4],
    /// Octets lus et écrits par seconde.
    pub speed: f64,
}

/// Durée montrée par les courbes.
pub const SPAN: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Run {
    /// Optimiser. Le jeu est déjà ouvert, ou l'utilisateur va l'ouvrir.
    Boost,
    /// Le jeu s'est ouvert sans qu'on demande rien : on mesure, sans rien changer ni bloquer.
    Quiet,
}

#[derive(Clone, Default)]
pub struct Engine {
    pub status: Arc<Mutex<Status>>,
    pub live: Arc<Mutex<Live>>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct Shared {
    cfg: Config,
    games: Vec<Game>,
    /// Programmes du jeu en cours, pour le reconnaître dans les mesures.
    playing: Vec<String>,
    /// Ses programmes ouverts, tant qu'on joue.
    pids: Vec<u32>,
    /// Jeu dont le boost vient d'être arrêté à la main : pas de relance automatique.
    ignore: Option<String>,
    /// Jeux déjà ouverts à l'arrivée de l'appli ou au réglage de l'option : seul un
    /// jeu qui s'ouvre déclenche le boost.
    open: Option<Vec<String>>,
}

/// En dessous, en secondes : un essai, pas une partie.
const MIN_PLAY: u64 = 60;
/// Une partie sans boost que personne n'a demandé de mesurer ne compte qu'à partir de là.
const MIN_QUIET: u64 = 600;

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// « 2,4 Go »
pub fn gb(bytes: u64) -> String {
    let v = bytes as f64 / GB;
    if v < 0.95 {
        dire!("{:.0} Mo", "{:.0} MB", bytes as f64 / 1024.0 / 1024.0)
    } else {
        if anglais() { format!("{v:.1} GB") } else { format!("{v:.1} Go").replace('.', ",") }
    }
}

const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

/// Services sans effet sur le jeu. Leur mode de démarrage n'est pas modifié :
/// un simple redémarrage du PC suffirait à les relancer.
const SERVICES: &[(&str, &str)] = &[
    ("WSearch", "indexation"),
    ("SysMain", "préchargement"),
    ("DiagTrack", "télémétrie"),
];

/// Téléchargements de Windows en arrière-plan. Windows Update lui-même n'est
/// pas arrêté : il reprend de toute façon à la fin de la partie.
const DOWNLOADS: &[(&str, &str)] = &[("BITS", "transferts de Windows"), ("DoSvc", "mises à jour")];

impl Engine {
    pub fn phase(&self) -> Phase {
        self.status.lock().unwrap().phase
    }

    /// La même, pour l'interface : une partie suivie d'elle-même ne bloque rien.
    pub fn shown_phase(&self) -> Phase {
        let s = self.status.lock().unwrap();
        if s.quiet { Phase::Idle } else { s.phase }
    }

    fn set_phase(&self, p: Phase) {
        self.status.lock().unwrap().phase = p;
    }

    fn say(&self, outcome: Outcome, text: impl Into<String>) {
        let text = text.into();
        log(&format!("  [{outcome:?}] {text}"));
        self.status.lock().unwrap().lines.push(Line { outcome, text });
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// L'interface pousse ici chaque changement de réglage.
    pub fn update(&self, cfg: &Config, games: &[Game]) {
        let mut s = self.shared.lock().unwrap();
        s.cfg = cfg.clone();
        s.games = games.to_vec();
    }

    /// Lance le boost dans un fil séparé : l'interface reste fluide, et la
    /// remise en état marche même fenêtre réduite.
    pub fn start(&self, game: Game, run: Run) {
        let quiet = self.shown_phase() != self.phase();
        if quiet && run != Run::Quiet {
            // La partie suivie sans boost laisse la place.
            self.request_stop();
            let me = self.clone();
            std::thread::spawn(move || {
                let t = Instant::now();
                while me.phase() != Phase::Idle && t.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                me.start(game, run)
            });
            return;
        }
        if run == Run::Boost && crate::health::busy() {
            return;
        }
        let cfg = self.shared.lock().unwrap().cfg.clone();
        {
            let mut s = self.status.lock().unwrap();
            if s.phase != Phase::Idle {
                return;
            }
            *s = Status {
                phase: Phase::Boosting,
                game: game.name.clone(),
                id: game.id.clone(),
                quiet: run == Run::Quiet,
                free_before: win::memory().free,
                ..Default::default()
            };
        }
        self.stop.store(false, Ordering::SeqCst);
        log(&format!("{} : {run:?}", game.name));
        let me = self.clone();
        std::thread::spawn(move || me.run(game, cfg, run));
    }

    /// Le jeu choisi dans l'appli, s'il est installé : nom, pour le menu près de l'horloge.
    pub fn chosen(&self) -> Option<Game> {
        let s = self.shared.lock().unwrap();
        s.games.iter().find(|g| g.id == s.cfg.selected && g.found()).cloned()
    }

    fn run(&self, game: Game, cfg: Config, run: Run) {
        let p = cfg.profile(&game.id);
        let boosted = run == Run::Boost;
        let setup = boosted.then(|| Setup::of(&p));
        // Une session interrompue garde les vraies valeurs d'origine : on la rétablit
        // d'abord, sinon on noterait comme « avant » des réglages déjà modifiés.
        if Session::pending().is_some() {
            recover();
        }
        let mut s = Session { game: game.name.clone(), ..Default::default() };
        let mut mode_changed = false;
        if boosted {
            if !s.save() {
                // Sans journal, pas de retour en arrière garanti : on ne touche à rien.
                self.say(Outcome::Failed, mot("Impossible d'écrire dans AppData : rien n'a été modifié", "Cannot write to AppData: nothing was changed"));
                self.finish(&game, run, None, None, mot("Boost annulé, rien n'a été modifié.", "Boost cancelled, nothing was changed.").into(), vec![]);
                return;
            }
            sound::play(Sound::Start);
            self.apply(&mut s, &game, &p, &apps::catalog(&cfg.custom_apps));
            mode_changed = self.apply_screen(&mut s, &p);
        } else {
            self.say(Outcome::Skipped, mot("Partie sans boost : aucun réglage modifié", "Session without boost: no setting changed"));
        }
        self.status.lock().unwrap().free_after = win::memory().free;

        let old = pids_of(&win::processes(), &game).into_iter().filter(|p| !win::any_window(&[*p])).collect();
        let presence = Presence::new(old);
        let score = self.watch(&s, &game, &p, boosted, presence);

        self.set_phase(Phase::Restoring);
        if mode_changed {
            win::reset_mode();
        }
        let failed = if boosted { restore(&mut s, true) } else { vec![] };
        if run != Run::Quiet {
            sound::play(Sound::End);
        }
        let secs = self.status.lock().unwrap().since.map(|t| t.elapsed().as_secs());
        let message = match (failed.is_empty(), run, secs) {
            (false, ..) => dire!("Non rétabli : {}. Un redémarrage du PC règle le reste.", "Not restored: {}. Restarting the PC fixes the rest.", failed.join(", ")),
            (_, Run::Quiet, None | Some(0..MIN_QUIET)) => mot("Partie sans boost trop courte pour compter : il faut 10 minutes.", "Session without boost too short to count: 10 minutes are needed.").into(),
            (_, Run::Quiet, _) => mot("Partie sans boost enregistrée.", "Session without boost saved.").into(),
            (_, _, None) if !self.stop.load(Ordering::SeqCst) => mot("Le jeu n'a pas démarré : réglages remis comme avant.", "The game did not start: settings are back as they were.").into(),
            (_, _, Some(0..MIN_PLAY)) => mot("Réglages remis comme avant. Moins d'une minute de jeu : pas ajouté à l'historique.", "Settings are back as they were. Under a minute of play: not added to the history.").into(),
            _ => mot("Réglages remis comme avant.", "Settings are back as they were.").into(),
        };
        // Avec l'option « Garder », ce ne serait pas vrai.
        let message = if boosted && Config::load().keep { message.replace("églages remis comme avant", "églages remis, sauf ceux que tu gardes").replace("ettings are back as they were", "ettings are back, except the ones you keep") } else { message };
        let closed = s.later.into_iter().filter(Closed::gone).collect();
        self.finish(&game, run, setup, score, message, closed);
    }

    /// `setup` : réglages du boost. Vide pour une partie sans boost.
    fn finish(&self, game: &Game, run: Run, setup: Option<Setup>, fps: Option<fps::Score>, message: String, closed: Vec<Closed>) {
        let boosted = setup.is_some();
        log(&format!("  fin : {message} {fps:?}"));
        let lighten = tidy::left();
        let (parts, heat, limit, watts, wanted, trace) = {
            let mut l = self.live.lock().unwrap();
            let trace = l.trace.finish();
            let card = l.card.as_ref().map_or("", |c| c.name.as_str());
            let hz = win::current_mode().map_or(0, |m| m.hz);
            let seen = laptop::seen(&history::load());
            if let Some(m) = l.tally.memory_line() {
                log(&format!("  {m}"));
            }
            (l.mean.get(), l.hottest, l.tally.verdict(&Facts { id: &game.id, card, fps, hz, seen, stuck: &l.stuck, trace: trace.as_ref(), lighten }), l.tally.watts(), l.tally.wanted(), trace)
        };
        {
            let mut s = self.shared.lock().unwrap();
            s.playing.clear();
            s.pids.clear();
        }
        let mut st = self.status.lock().unwrap();
        let secs = st.since.map_or(0, |t| t.elapsed().as_secs());
        let play = Play {
            id: game.id.clone(),
            name: game.name.clone(),
            date: win::now(),
            secs,
            boosted,
            fps,
            freed: if boosted { st.free_after.saturating_sub(st.free_before) } else { 0 },
            heat,
            parts,
            limit,
            watts,
            setup,
            wanted,
            trace,
        };
        let quiet = run == Run::Quiet;
        // Sans boost, ce sont dix minutes passées devant le jeu, pas dix minutes ouvert.
        let played = if quiet { history::front(&play) >= MIN_QUIET } else { secs >= MIN_PLAY };
        if quiet && !played {
            log("  pas gardée : moins de 10 minutes devant le jeu");
        }
        if played {
            if let Some((h, s)) = fps.and_then(|f| Some((f.hitches?, f.watched))) {
                log(&format!("  saccades : {h} en {} min", s / 60));
            }
            if let Some(l) = &play.limit {
                log(&format!("  frein : {} {}", l.why, l.todo));
            }
            history::add(play.clone());
        }
        st.phase = Phase::Idle;
        st.since = None;
        st.fps = None;
        st.away = false;
        st.quiet = false;
        st.ending = (played || !quiet).then_some(Summary { play, played, quiet, message, closed });
    }

    // ───────────── Mesures en continu ─────────────

    /// À appeler une fois au démarrage. `wake` redessine la fenêtre.
    pub fn observe(&self, wake: impl Fn() + Send + 'static) {
        let me = self.clone();
        std::thread::spawn(move || {
            let card = metrics::card();
            let mut probe = Probe::new(&card);
            log(&format!("carte graphique : {card:?}, compteurs : {}", probe.has_gpu()));
            me.live.lock().unwrap().card = card;
            let mut last = Phase::Idle;
            let mut next = Instant::now() + Duration::from_millis(400);
            let mut scan = Instant::now();
            let mut hot: Option<Instant> = None;
            let mut shown: Option<Overlay> = None;
            loop {
                std::thread::sleep(Duration::from_millis(120));
                let phase = me.phase();
                let changed = phase != last;
                last = phase;
                let visible = me.live.lock().unwrap().seen.is_some_and(|s| s.elapsed() < Duration::from_secs(3));
                if Instant::now() >= next || (changed && visible) {
                    let quick = matches!(phase, Phase::Boosting | Phase::Restoring);
                    // En jeu, fenêtre réduite : une mesure toutes les 5 s suffit pour le bilan.
                    let wait = match (visible, phase) {
                        (true, _) if quick => 250,
                        (true, _) => 1000,
                        // L'overlay demande des chiffres frais.
                        (_, Phase::Playing) if shown.is_some() => 2000,
                        _ if overlay::asked() => 1000,
                        (_, Phase::Playing) => 5000,
                        _ => 0,
                    };
                    if wait > 0 {
                        me.measure(&mut probe, phase, &mut hot);
                    }
                    me.overlay(&mut shown);
                    next = Instant::now() + Duration::from_millis(if wait == 0 { 1000 } else { wait });
                    if visible {
                        wake();
                    }
                }
                if changed {
                    wake();
                }
                if me.shown_phase() == Phase::Idle && scan.elapsed() > Duration::from_secs(3) {
                    scan = Instant::now();
                    me.spot_game();
                }
            }
        });
    }

    fn measure(&self, probe: &mut Probe, phase: Phase, hot: &mut Option<Instant>) {
        let (list, playing, limit) = {
            let s = self.shared.lock().unwrap();
            (apps::catalog(&s.cfg.custom_apps), s.playing.clone(), s.cfg.heat_limit)
        };
        let s = probe.sample(&playing, &list);
        if phase == Phase::Playing && limit > 0 && s.heat.is_some_and(|h| h >= limit as f32) {
            if hot.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) {
                *hot = Some(Instant::now());
                sound::play(Sound::Heat);
                self.say(Outcome::Failed, dire!("Carte graphique à {:.0} °C : baisse les réglages du jeu", "Graphics card at {:.0} °C: lower the game settings", s.heat.unwrap_or(0.0)));
            }
        }
        let away = self.status.lock().unwrap().away;
        let mut l = self.live.lock().unwrap();
        if phase == Phase::Playing {
            if !away {
                l.mean.add(&s);
                l.tally.add(&s);
            }
            l.hottest = match (l.hottest, s.heat) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        }
        l.series.extend(s.heat.map(|h| (Instant::now(), h)));
        // Un point de plus que la durée montrée : la courbe touche le bord gauche.
        while l.series.get(1).is_some_and(|x| x.0.elapsed() > SPAN) {
            l.series.pop_front();
        }
        let disk = s.disk.map(|d| Parts { other: d.busy, ..Default::default() });
        l.flow.push_back(Tick { at: Instant::now(), parts: [Some(s.parts_mem), Some(s.parts_cpu), s.parts_gpu, disk], speed: s.disk.map_or(0.0, |d| d.speed) });
        while l.flow.get(1).is_some_and(|x| x.at.elapsed() > SPAN) {
            l.flow.pop_front();
        }
        l.sample = s;
        l.ready = true;
    }

    /// Un jeu connu est ouvert. S'il vient d'apparaître et que l'option est allumée, on booste.
    /// Sinon, la partie est suivie sans rien changer, pour être comparée.
    fn spot_game(&self) {
        let quiet = self.phase() != Phase::Idle;
        let found = {
            let mut s = self.shared.lock().unwrap();
            let auto = s.cfg.auto_boost;
            if !auto {
                s.open = None;
            }
            if s.games.is_empty() || quiet && !auto {
                return;
            }
            let procs = win::processes();
            // Une vraie fenêtre : un reste de jeu en arrière-plan ne lance rien.
            let on: Vec<String> = s.games.iter().filter(|g| win::any_window(&pids_of(&procs, g))).map(|g| g.id.clone()).collect();
            if s.ignore.as_ref().is_some_and(|i| !on.contains(i)) {
                s.ignore = None;
            }
            let before = if auto { s.open.replace(on.clone()).unwrap_or_else(|| on.clone()) } else { on.clone() };
            let free = |id: &&String| Some(*id) != s.ignore.as_ref();
            let new = on.iter().filter(free).find(|id| !before.contains(id)).map(|id| (id, Run::Boost));
            let seen = on.iter().find(free).filter(|_| !quiet).map(|id| (id, Run::Quiet));
            new.or(seen).and_then(|(id, run)| Some((s.games.iter().find(|g| g.id == *id)?.clone(), run)))
        };
        if let Some((g, run)) = found {
            self.start(g, run);
        }
    }

    // ───────────── Application ─────────────

    fn apply(&self, s: &mut Session, game: &Game, p: &Profile, list: &[App]) {
        let o = p.options;
        if o.power {
            self.power(s);
        }
        if o.game_mode {
            let a = set_dword(s, "Software\\Microsoft\\GameBar", "AutoGameModeEnabled", 1);
            let b = set_dword(s, "Software\\Microsoft\\GameBar", "AllowAutoGameMode", 1);
            let c = set_dword(s, "System\\GameConfigStore", "GameDVR_Enabled", 0);
            let d = set_dword(s, "Software\\Microsoft\\Windows\\CurrentVersion\\GameDVR", "AppCaptureEnabled", 0);
            self.report(a && b && c && d, mot("Mode Jeu activé, capture vidéo coupée", "Game Mode on, video capture off"), mot("Mode Jeu non modifié", "Game Mode not changed"));
        }
        if o.gpu {
            let n = game.main_exes.iter().filter(|e| prefer_fast_gpu(s, e)).count();
            if n > 0 {
                self.say(Outcome::Done, mot("Carte graphique la plus puissante réservée au jeu", "Most powerful graphics card set for the game"));
            } else {
                self.say(Outcome::Skipped, mot("Carte graphique : programme du jeu introuvable", "Graphics card: game program not found"));
            }
        }
        if o.effects {
            s.animations_before = Some(win::animations_enabled());
            s.save();
            win::set_animations(false, false);
            let ok = set_dword(s, EFFECTS, "EnableTransparency", 0);
            win::broadcast_theme_change();
            self.report(ok, mot("Transparence et animations de Windows coupées", "Windows transparency and animations off"), mot("Effets visuels non modifiés", "Visual effects not changed"));
        }
        if o.notifications {
            let n = "Software\\Microsoft\\Windows\\CurrentVersion";
            s.toasts = true;
            let ok = set_dword(s, &format!("{n}\\PushNotifications"), "ToastEnabled", 0);
            self.report(ok && win::restart_notifications(), mot("Notifications coupées", "Notifications off"), mot("Notifications : Windows a refusé", "Notifications: Windows refused"));
        }
        if o.services {
            self.pause(s, SERVICES, mot("Services en pause", "Services paused"));
        }
        if o.downloads {
            self.pause(s, DOWNLOADS, mot("Téléchargements en pause", "Downloads paused"));
        }
        if o.close_apps {
            self.close_apps(s, game, p, list);
        }
        if o.slow_background {
            self.slow_background(s, game, list);
        }
        if o.free_memory {
            self.game_first(s, game, list);
            let before = win::memory().free;
            if !pids_of(&win::processes(), game).is_empty() {
                // Cette réserve contient surtout les fichiers du jeu : il devrait les relire.
                self.say(Outcome::Skipped, mot("Mémoire en réserve gardée : le jeu est déjà ouvert", "Memory cache kept: the game is already open"));
            } else if win::purge_standby() {
                std::thread::sleep(Duration::from_millis(300));
                let gain = win::memory().free.saturating_sub(before);
                let extra = if gain > 50 << 20 { dire!(" ({} récupérés)", " ({} freed)", gb(gain)) } else { String::new() };
                self.say(Outcome::Done, dire!("Mémoire en réserve vidée{extra}", "Memory cache cleared{extra}"));
            } else {
                self.say(Outcome::Failed, mot("Mémoire en réserve : Windows a refusé", "Memory cache: Windows refused"));
            }
        }
        if o.priority && game.protected {
            self.say(Outcome::Skipped, mot("Priorité du jeu laissée telle quelle (anticheat)", "Game priority left as is (anti-cheat)"));
        }
    }

    fn pause(&self, s: &mut Session, list: &[(&str, &'static str)], title: &str) {
            let mut done = vec![];
            for (name, label) in list {
                if win::service_running(name) {
                    s.services.push(name.to_string());
                    s.save();
                    if win::stop_service(name) {
                        done.push(fixe(label));
                    } else {
                        s.services.pop();
                        s.save();
                    }
                }
            }
            if done.is_empty() {
                self.say(Outcome::Skipped, dire!("{title} : rien à arrêter", "{title}: nothing to stop"));
            } else {
                self.say(Outcome::Done, format!("{title} : {}", done.join(", ")));
            }
    }

    fn report(&self, ok: bool, done: &str, failed: &str) {
        if ok { self.say(Outcome::Done, done) } else { self.say(Outcome::Failed, failed) }
    }

    fn power(&self, s: &mut Session) {
        let Some(before) = win::active_power_plan() else {
            self.say(Outcome::Failed, mot("Alimentation : mode actuel illisible, non modifié", "Power: current mode unreadable, not changed"));
            return;
        };
        if before == HIGH_PERFORMANCE || before == ULTIMATE {
            self.say(Outcome::Skipped, mot("Alimentation déjà au maximum", "Power already at maximum"));
            return;
        }
        s.power_before = Some(before);
        s.save();
        if win::set_power_plan(HIGH_PERFORMANCE) {
            self.say(Outcome::Done, mot("Alimentation en performances élevées", "Power set to high performance"));
            return;
        }
        // Certains PC portables cachent ce mode : on en crée une copie, supprimée après la partie.
        if let Some(c) = win::duplicate_power_plan(ULTIMATE) {
            s.power_created = Some(c.clone());
            s.save();
            if win::set_power_plan(&c) {
                self.say(Outcome::Done, mot("Alimentation en performances ultimes", "Power set to ultimate performance"));
                return;
            }
        }
        self.say(Outcome::Failed, mot("Alimentation : ce PC ne propose pas le mode performances", "Power: this PC has no performance mode"));
    }

    /// Le lanceur du jeu choisi doit rester ouvert.
    fn needed(game: &Game, key: &str) -> bool {
        matches!((game.store, key), (Store::Steam, "steam") | (Store::Epic, "epic"))
    }

    fn close_apps(&self, s: &mut Session, game: &Game, p: &Profile, list: &[App]) {
        self.live.lock().unwrap().stuck.clear();
        let mut closed = vec![];
        let mut todo = vec![];
        let procs = win::processes();
        for r in apps::running(list, &win::usage()) {
            let Some(app) = list.iter().find(|a| a.key == r.key) else { continue };
            let is_game = game.processes.iter().any(|g| app.owns(g));
            if Self::needed(game, &r.key) || is_game || !apps::closes(p, app) {
                continue;
            }
            if app.service {
                self.pause_services(s, app);
            }
            // Le premier nom ouvert : une même appli existe parfois en 64 et en 32 bits.
            let main = app.names.iter().find_map(|n| procs.iter().find(|q| q.name.eq_ignore_ascii_case(n)));
            let path = main.and_then(|q| win::proc_path(q.pid));
            let back = Self::way_back(app, &procs, main.map(|q| q.name.as_str()), path.as_deref());
            todo.push((app, path, back));
        }
        // Steam et OneDrive savent se quitter proprement : on le leur demande d'abord,
        // et ils finissent pendant qu'on ferme les autres.
        let asked = Instant::now();
        for (app, path, _) in &todo {
            if let (false, Some(p)) = (app.leave.is_empty(), path) {
                win::launch(p, app.leave);
            }
        }
        todo.sort_by_key(|t| !t.0.leave.is_empty());
        for (app, _, back) in todo {
            if !app.leave.is_empty() {
                win::wait_gone(&app.names, Duration::from_secs(12).saturating_sub(asked.elapsed()));
            }
            // Option choisie : pas de question, et tous les onglets sont enregistrés.
            let gone = app.browser && p.force_browsers && win::has_window(&app.names) && win::end_session(&app.names);
            match if gone { win::Closed::Yes } else { win::close_app(&app.names) } {
                win::Closed::Yes => {
                    closed.push(fixe(&app.label).to_string());
                    if let Some((c, window)) = back {
                        if window || !p.options.reopen { &mut s.later } else { &mut s.reopen }.push(c);
                        s.save();
                    }
                }
                win::Closed::Back => self.say(Outcome::Failed, dire!("{} se relance toute seule, laissée ouverte", "{} keeps restarting itself, left open", app.label)),
                win::Closed::Refused => {
                    // Fermée à la main pendant la partie, elle sera proposée comme les autres.
                    if let Some((c, _)) = back {
                        s.later.push(c);
                        s.save();
                    }
                    if app.browser {
                        self.live.lock().unwrap().stuck = app.label.clone();
                    }
                    self.say(Outcome::Failed, dire!("{} attend une réponse de ta part, laissé ouvert", "{} is waiting for your answer, left open", app.label))
                }
            }
        }
        if closed.is_empty() {
            self.say(Outcome::Skipped, mot("Aucune appli à fermer", "No app to close"));
        } else {
            self.say(Outcome::Done, dire!("Applis fermées : {}", "Apps closed: {}", closed.join(", ")));
        }
    }

    /// Arrête les services d'une appli. Ils repartent après la partie, comme ceux de Windows.
    fn pause_services(&self, s: &mut Session, app: &App) {
        let mut stopped = false;
        for name in win::services_of(&win::pids_named(&app.names)) {
            s.services.push(name.clone());
            s.save();
            if win::stop_service(&name) {
                stopped = true;
            } else {
                s.services.pop();
                s.save();
            }
        }
        if stopped {
            // Le temps de finir proprement ; ce qui reste est fermé comme une appli ordinaire.
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end && !win::services_of(&win::pids_named(&app.names)).is_empty() {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    /// Comment rouvrir une appli après la partie, et si elle avait une fenêtre. Rien pour un
    /// navigateur ou une appli du Microsoft Store qui tournait sans fenêtre : elle s'ouvrirait
    /// en grand.
    fn way_back(app: &App, procs: &[win::Proc], exe: Option<&str>, path: Option<&str>) -> Option<(Closed, bool)> {
        let store = |p: &str| p.contains("\\WindowsApps\\") || p.contains("\\SystemApps\\");
        let window = win::has_window(&app.names) && !app.background;
        let (path, args) = match path {
            Some(_) if !window && app.browser => return None,
            Some(p) if !store(p) => {
                let quiet = || exe.and_then(tidy::quiet_start).unwrap_or_else(|| app.quiet.to_string());
                (p.to_string(), if window { app.back.to_string() } else { quiet() })
            }
            // Celles du Store ne se relancent pas par leur chemin, mais par leur identifiant.
            _ if window => {
                let id = procs.iter().filter(|q| app.owns(&q.name)).find_map(|q| win::store_app(q.pid))?;
                (format!("{}{id}", win::STORE), String::new())
            }
            _ => return None,
        };
        Some((Closed { label: fixe(&app.label).to_string(), names: app.names.clone(), path, args }, window))
    }

    fn slow_background(&self, s: &mut Session, game: &Game, list: &[App]) {
        let mut done = vec![];
        let own = win::family(&win::processes(), &game.processes);
        for r in apps::running(list, &win::usage()) {
            let Some(app) = list.iter().find(|a| a.key == r.key) else { continue };
            if app.never_slow || Self::needed(game, &r.key) || game.processes.iter().any(|g| app.owns(g)) {
                continue;
            }
            for pid in r.pids.iter().filter(|p| !own.contains(p)) {
                if let Some(old) = win::set_priority(*pid, BELOW_NORMAL_PRIORITY_CLASS) {
                    s.slowed.push(Slowed { pid: *pid, name: app.names.join("|"), priority: old });
                    win::set_eco(*pid, true);
                }
            }
            done.push(fixe(&r.label).to_string());
        }
        s.save();
        if !done.is_empty() {
            self.say(Outcome::Done, dire!("Applis ralenties : {}", "Apps slowed down: {}", done.join(", ")));
        }
    }

    /// Quand la mémoire manque, Windows en reprend d'abord aux programmes de fond.
    /// Rien n'est fermé, et chacun retrouve son rang après la partie.
    fn game_first(&self, s: &mut Session, game: &Game, list: &[App]) {
        let before = win::memory().free;
        let own = win::family(&win::processes(), &game.processes);
        for u in win::usage() {
            let known = apps::HELPERS.iter().any(|h| h.eq_ignore_ascii_case(&u.name)) || list.iter().any(|a| !a.never_slow && a.owns(&u.name));
            if !known || own.contains(&u.pid) {
                continue;
            }
            if let Some(old) = win::set_memory_priority(u.pid, LOW_MEMORY_PRIORITY) {
                s.hinted.push(Slowed { pid: u.pid, name: u.name, priority: old });
            }
        }
        s.save();
        still_there(&s.hinted).for_each(|p| win::trim_memory(p.pid));
        if !s.hinted.is_empty() {
            let gain = win::memory().free.saturating_sub(before);
            let extra = if gain > 50 << 20 { dire!(" ({} récupérés)", " ({} freed)", gb(gain)) } else { String::new() };
            self.say(Outcome::Done, dire!("Mémoire : le jeu passe avant {} programmes de fond{extra}", "Memory: the game comes before {} background programs{extra}", s.hinted.len()));
        }
    }

    fn apply_screen(&self, s: &mut Session, p: &Profile) -> bool {
        if p.second_screen_off {
            if win::screen_count() > 1 {
                s.screens = true;
                s.save();
                self.report(win::main_screen_only(), mot("Deuxième écran éteint", "Second screen off"), mot("Deuxième écran : Windows a refusé", "Second screen: Windows refused"));
            } else {
                self.say(Outcome::Skipped, mot("Deuxième écran : un seul est branché", "Second screen: only one is connected"));
            }
        }
        let (Some((w, h)), Some(cur)) = (p.resolution, win::current_mode()) else { return false };
        let Some(m) = reduced_modes(cur, &win::all_modes()).into_iter().find(|m| (m.w, m.h) == (w, h)) else {
            return false;
        };
        let ok = win::set_mode_temporary(m);
        self.report(ok, &dire!("Écran en {w} × {h} pendant la partie", "Screen at {w} × {h} during the session"), mot("Résolution refusée par l'écran", "Resolution refused by the screen"));
        ok
    }

    // ───────────── Surveillance ─────────────

    fn watch(&self, s: &Session, game: &Game, p: &Profile, boosted: bool, mut presence: Presence) -> Option<fps::Score> {
        /// Jeu fermé : délai avant la fin du boost. Un jeu qui se relance tout seul (mise à
        /// jour) le fait dans ses premières minutes, et ne doit pas y mettre fin.
        const GRACE: Duration = Duration::from_secs(12);
        const GRACE_LATER: Duration = Duration::from_secs(4);
        const FIRST_MINUTES: Duration = Duration::from_secs(180);
        /// Un boost oublié, dont le jeu ne démarre jamais, s'arrête de lui-même.
        const FORGOTTEN: Duration = Duration::from_secs(45 * 60);
        let started = Instant::now();
        self.set_phase(Phase::Waiting);
        let mut last_seen: Option<Instant> = None;
        let mut last_relief = Instant::now();
        let mut reliefs = 0;
        // Ce que l'appli elle-même coûte pendant la partie, pour le journal.
        let mut own: Option<(Instant, Duration)> = None;
        let mut raised: Vec<u32> = vec![];
        let mut fps: Option<Fps> = None;
        // Certains jeux n'ont jamais leur fenêtre au premier plan sous leur propre nom : tant
        // qu'on ne l'y a pas vue, on ne peut pas dire qu'elle en est partie.
        let mut was_front = false;
        let (mut traced, mut hitches) = (Instant::now(), 0);
        loop {
            let pids = pids_of(&win::processes(), game);
            let current = pids.clone();
            if presence.playing(&pids, win::any_window(&pids), Instant::now()) {
                if last_seen.is_none() {
                    {
                        let mut l = self.live.lock().unwrap();
                        l.mean = Mean::default();
                        l.tally = Tally::default();
                        l.trace = Recorder::default();
                        l.hottest = None;
                    }
                    self.shared.lock().unwrap().playing = game.processes.clone();
                    match Fps::start(pids.clone()) {
                        Ok(f) => fps = Some(f),
                        Err(c) => log(&format!("  images par seconde indisponibles, code {c}")),
                    }
                    // Notre propre mémoire repart au jeu : Windows la rendra si besoin.
                    if boosted {
                        win::set_memory_priority(std::process::id(), LOW_MEMORY_PRIORITY);
                    }
                    win::trim_memory(std::process::id());
                    let mut st = self.status.lock().unwrap();
                    st.phase = Phase::Playing;
                    st.since = Some(Instant::now());
                }
                if last_seen.is_none() {
                    traced = Instant::now();
                    own = Some((traced, win::own_cpu()));
                }
                last_seen = Some(Instant::now());
                self.status.lock().unwrap().leaving = false;
                let away = self.away(&pids, &mut was_front, &fps);
                let mut m = Moment { secs: traced.elapsed().as_secs_f32(), memory: win::memory().used_ratio(), away, ..Default::default() };
                traced = Instant::now();
                if let Some(f) = &fps {
                    f.follow(pids.clone());
                    m.fps = f.live();
                    let n = f.hitches();
                    m.hitches = n.saturating_sub(hitches);
                    hitches = n;
                    self.status.lock().unwrap().fps = m.fps;
                }
                {
                    let mut l = self.live.lock().unwrap();
                    m.heat = l.sample.heat;
                    l.trace.add(m);
                }
                self.shared.lock().unwrap().pids.clone_from(&pids);
                if boosted && p.options.priority && !game.protected {
                    for pid in pids {
                        if !raised.contains(&pid) {
                            raised.push(pid);
                            if win::set_priority(pid, HIGH_PRIORITY_CLASS).is_some() && raised.len() == 1 {
                                self.say(Outcome::Done, mot("Priorité haute donnée au jeu", "High priority given to the game"));
                            }
                        }
                    }
                }
            } else if let Some(gone) = last_seen.map(|t| t.elapsed()) {
                let mut st = self.status.lock().unwrap();
                st.leaving = true;
                let long = st.since.is_some_and(|t| t.elapsed() > FIRST_MINUTES);
                if gone > if long { GRACE_LATER } else { GRACE } {
                    // Le délai d'attente ne compte pas comme du temps de jeu.
                    st.since = st.since.and_then(|t| t.checked_add(gone));
                    break;
                }
            } else if started.elapsed() > FORGOTTEN {
                break;
            }
            // Mémoire presque pleine en jeu : on resserre les applis restées ouvertes qui ont
            // regonflé. Rarement, et sans vider la réserve de Windows : elle compte déjà comme
            // libre, et le disque ne travaille pas pour rien en pleine partie.
            let m = win::memory();
            if boosted && p.options.free_memory && m.free < m.total / 16 && last_relief.elapsed() > Duration::from_secs(120) {
                let big: Vec<u32> = win::usage().into_iter().filter(|u| u.mem > 40 << 20).map(|u| u.pid).collect();
                still_there(&s.hinted).filter(|q| big.contains(&q.pid)).for_each(|q| win::trim_memory(q.pid));
                last_relief = Instant::now();
                reliefs += 1;
            }
            if (0..10).any(|_| {
                std::thread::sleep(Duration::from_millis(200));
                // Suivi de près : sinon, deux secondes d'Alt + Tab compteraient dans le jeu.
                if fps.is_some() {
                    self.away(&current, &mut was_front, &fps);
                }
                self.stop.load(Ordering::SeqCst)
            }) {
                // Arrêt demandé en pleine partie : le jeu retrouve sa priorité normale.
                for pid in raised {
                    win::set_priority(pid, NORMAL_PRIORITY_CLASS);
                }
                self.shared.lock().unwrap().ignore = Some(game.id.clone());
                break;
            }
        }
        if let Some((t, cpu)) = own.filter(|o| o.0.elapsed().as_secs() >= MIN_PLAY) {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
            let part = win::own_cpu().saturating_sub(cpu).as_secs_f32() / t.elapsed().as_secs_f32() / cores;
            log(&format!("  Plein Régime : {:.2} % du processeur en jeu", part * 100.0));
        }
        if reliefs > 0 {
            log(&format!("  mémoire resserrée {reliefs} fois en jeu"));
        }
        win::set_memory_priority(std::process::id(), NORMAL_MEMORY_PRIORITY);
        let score = fps.as_ref().and_then(|f| f.score());
        if let Some(l) = fps.as_ref().map(|f| f.lengths()).filter(|l| !l.is_empty()) {
            log(&format!("  durée des saccades : {l}"));
        }
        drop(fps);
        score
    }
}

impl Engine {
    /// Le jeu est-il derrière une autre fenêtre ? Prévient la mesure des images.
    fn away(&self, pids: &[u32], was_front: &mut bool, fps: &Option<Fps>) -> bool {
        let front = win::in_front(pids);
        *was_front |= front;
        let away = *was_front && !front;
        if let Some(f) = fps {
            f.away(away);
        }
        self.status.lock().unwrap().away = away;
        away
    }

    /// Mesures du moment, dans l'ordre de `Measure::ALL`. Les parts sont en pour cent.
    pub fn measures(&self) -> [Option<f32>; 5] {
        let fps = self.status.lock().unwrap().fps;
        let l = self.live.lock().unwrap();
        let s = &l.sample;
        let part = |v: f32| l.ready.then_some(v * 100.0);
        [fps, s.heat, part(s.parts_mem.total()), part(s.parts_cpu.total()), s.parts_gpu.map(|g| g.total() * 100.0)]
    }

    /// Tient à jour l'overlay : pendant une partie, ou dès que l'appli est réduite en
    /// overlay. Sinon, il est retiré.
    fn overlay(&self, slot: &mut Option<Overlay>) {
        let playing = self.phase() == Phase::Playing && !self.status.lock().unwrap().leaving;
        let (on, corner, percent, limit, wanted, pids) = {
            let s = self.shared.lock().unwrap();
            let c = &s.cfg;
            (c.overlay, c.corner, c.overlay_scale, c.heat_limit, c.shown.clone(), s.pids.clone())
        };
        if !(overlay::asked() || playing && on) || self.barred() {
            *slot = None;
            return;
        }
        let read = self.measures();
        let shown = Measure::ALL.into_iter().zip(read).filter(|(m, _)| wanted.contains(m)).filter_map(|(what, v)| {
            let v = v?;
            let alert = match what {
                Measure::Heat => limit > 0 && v >= limit as f32,
                Measure::Memory => v >= 95.0,
                _ => false,
            };
            Some(Shown { what, value: v.round() as u32, alert })
        });
        let r = Reading { shown: shown.collect(), corner, percent };
        slot.get_or_insert_with(Overlay::start).set(r, &pids);
    }

    /// Un jeu où l'overlay est interdit est ouvert, ou va l'être.
    pub fn barred(&self) -> bool {
        if self.shared.lock().unwrap().cfg.overlay_valorant {
            return false;
        }
        let id = self.status.lock().unwrap().id.clone();
        (self.phase() != Phase::Idle && id == VALORANT) || win::processes().iter().any(|p| is_valorant(&p.name))
    }
}

const VALORANT: &str = "valorant";

fn is_valorant(program: &str) -> bool {
    program.to_lowercase().starts_with(VALORANT)
}

/// L'overlay est une simple fenêtre, mais l'anticheat de Valorant est le plus strict : on
/// n'affiche rien par-dessus ce jeu, sauf si l'utilisateur l'a demandé.
pub fn strictest(game: &Game) -> bool {
    game.id == VALORANT || game.processes.iter().any(|p| is_valorant(p))
}

fn pids_of(procs: &[win::Proc], game: &Game) -> Vec<u32> {
    procs.iter().filter(|q| game.processes.iter().any(|n| q.name.eq_ignore_ascii_case(n))).map(|q| q.pid).collect()
}

/// Sait si la partie continue. Certains jeux, Roblox surtout, laissent un
/// programme tourner après la fermeture : c'est la fenêtre qui fait foi.
#[derive(Default)]
struct Presence {
    /// Restes d'une partie précédente, déjà là sans fenêtre avant le lancement.
    old: Vec<u32>,
    first_seen: HashMap<u32, Instant>,
    windowed: bool,
}

impl Presence {
    /// Temps laissé à un programme tout juste lancé pour ouvrir sa fenêtre.
    const LOADING: Duration = Duration::from_secs(60);

    /// `old` : programmes du jeu déjà ouverts sans fenêtre.
    fn new(old: Vec<u32>) -> Presence {
        Presence { old, ..Default::default() }
    }

    fn playing(&mut self, pids: &[u32], window: bool, now: Instant) -> bool {
        self.first_seen.retain(|p, _| pids.contains(p));
        for p in pids.iter().filter(|p| !self.old.contains(p)) {
            self.first_seen.entry(*p).or_insert(now);
        }
        self.windowed |= window;
        let loading = self.first_seen.values().any(|t| now.duration_since(*t) < Self::LOADING);
        // Aucune fenêtre vue depuis le début : appli du Store, dont Windows cache la
        // fenêtre. On se fie alors au programme seul.
        window || loading || (!self.windowed && !self.first_seen.is_empty())
    }
}

/// Vérifie les règles de présence sans jeu réel.
pub fn self_check() -> bool {
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    let mut p = Presence::default();
    let normal = !p.playing(&[], false, at(0)) // rien
        && p.playing(&[1], false, at(5)) // chargement
        && p.playing(&[1], true, at(20)) // en jeu
        && !p.playing(&[1], false, at(300)) // fenêtre fermée, reste en arrière-plan
        && p.playing(&[1, 2], false, at(310)) // nouvelle partie qui charge
        && !p.playing(&[], false, at(320));
    let mut q = Presence::default();
    let store = q.playing(&[7], false, at(0)) && q.playing(&[7], false, at(4000)) && !q.playing(&[], false, at(4001));
    let mut r = Presence::new(vec![3]);
    let leftover = !r.playing(&[3], false, at(0)) // reste d'hier, ignoré
        && r.playing(&[3, 4], false, at(9)) // le vrai jeu arrive
        && r.playing(&[3, 4], true, at(30))
        && !r.playing(&[3], false, at(500));
    normal && store && leftover
}

// ───────────────────────── Registre ─────────────────────────

fn user() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn reg_type(n: u32) -> RegType {
    match n {
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        11 => REG_QWORD,
        _ => REG_DWORD,
    }
}

fn backup(s: &mut Session, path: &str, name: &str) -> bool {
    if s.registry.iter().any(|b| b.path == path && b.name == name) {
        return true;
    }
    let old = user().open_subkey(path).and_then(|k| k.get_raw_value(name)).ok();
    let old = old.map(|v| (v.vtype as u32, v.bytes.to_vec()));
    s.registry.push(RegBackup { path: path.into(), name: name.into(), old });
    s.save()
}

fn set_dword(s: &mut Session, path: &str, name: &str, v: u32) -> bool {
    backup(s, path, name) && user().create_subkey(path).and_then(|(k, _)| k.set_value(name, &v)).is_ok()
}

const GPUS: &str = "Software\\Microsoft\\DirectX\\UserGpuPreferences";

fn prefer_fast_gpu(s: &mut Session, exe: &str) -> bool {
    let path = GPUS;
    let old = user().open_subkey(path).and_then(|k| k.get_value::<String, _>(exe)).unwrap_or_default();
    // La même ligne contient parfois d'autres réglages d'affichage : on les garde.
    let kept: String = old.split(';').filter(|x| !x.is_empty() && !x.starts_with("GpuPreference=")).map(|x| format!("{x};")).collect();
    backup(s, path, exe)
        && user().create_subkey(path).and_then(|(k, _)| k.set_value(exe, &format!("{kept}GpuPreference=2;"))).is_ok()
}

fn undo(b: &RegBackup) -> bool {
    match &b.old {
        Some((t, bytes)) => user()
            .create_subkey(&b.path)
            .and_then(|(k, _)| k.set_raw_value(&b.name, &RegValue { bytes: bytes.clone(), vtype: reg_type(*t) }))
            .is_ok(),
        None => match user().open_subkey_with_flags(&b.path, KEY_SET_VALUE) {
            Ok(k) => k.delete_value(&b.name).map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |_| true),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        },
    }
}

// ───────────────────────── Remise en état ─────────────────────────

/// Applis ralenties encore ouvertes. Un numéro a pu être réattribué à un autre
/// programme entre-temps : on vérifie le nom.
fn still_there(list: &[Slowed]) -> impl Iterator<Item = &Slowed> {
    let procs = win::processes();
    list.iter().filter(move |p| procs.iter().any(|q| q.pid == p.pid && p.name.split('|').any(|n| q.name.eq_ignore_ascii_case(n))))
}

/// Ce qui resterait modifié même après un redémarrage : alimentation et registre.
fn restore_lasting(s: &Session) -> Vec<String> {
    let mut failed = vec![];
    if let Some(p) = &s.power_before {
        if !win::set_power_plan(p) {
            failed.push(mot("le mode d'alimentation", "the power mode").into());
        }
    }
    if let Some(c) = &s.power_created {
        win::delete_power_plan(c);
    }
    if !s.registry.iter().rev().fold(true, |ok, b| undo(b) && ok) {
        failed.push(mot("un réglage Windows", "a Windows setting").into());
    }
    failed
}

// ───────────────────────── Réglages gardés après la partie ─────────────────────────

/// Ce que l'option « Garder » laisse en place : de quoi revenir en arrière le jour où elle est
/// coupée. Les applis, les services, les notifications et l'alimentation reviennent toujours.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    registry: Vec<RegBackup>,
    animations: Option<bool>,
}

const KEPT: &str = "garde.json";
const EFFECTS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

/// Réglages sans gêne au quotidien. `effects` : la transparence de Windows aussi.
fn harmless(path: &str, effects: bool) -> bool {
    path == EFFECTS && effects || ["Software\\Microsoft\\GameBar", "System\\GameConfigStore", "Software\\Microsoft\\Windows\\CurrentVersion\\GameDVR", GPUS].contains(&path)
}

/// Sort de la session ce qui doit rester en place. L'ancienne valeur est d'abord notée à part.
fn set_aside(s: &mut Session) {
    let c = Config::load();
    if !c.keep {
        return;
    }
    // Le thème Transparent a besoin des effets de Windows : il ne les garde pas coupés.
    let effects = !c.glass;
    let mut k: Kept = load_json(KEPT).unwrap_or_default();
    let (stay, back): (Vec<_>, Vec<_>) = s.registry.drain(..).partition(|b| harmless(&b.path, effects));
    for b in &stay {
        // Déjà gardé par une partie d'avant : la valeur d'origine est la première notée.
        if !k.registry.iter().any(|x| x.path == b.path && x.name == b.name) {
            k.registry.push(b.clone());
        }
    }
    let moving = s.animations_before.filter(|_| effects);
    if k.animations.is_none() {
        k.animations = moving;
    }
    if !save_json(KEPT, &k) {
        s.registry = stay.into_iter().chain(back).collect();
        return;
    }
    if moving.is_some() {
        s.animations_before = None;
        win::set_animations(false, true);
        win::broadcast_theme_change();
    }
    s.registry = back;
    s.save();
    log(&format!("  réglages gardés : {}", stay.len()));
}

/// L'option « Garder » est coupée : tout revient. Vrai si Windows a tout accepté.
pub fn release_kept() -> bool {
    let Some(mut k) = load_json::<Kept>(KEPT) else { return true };
    k.registry.retain(|b| !undo(b));
    if let Some(a) = k.animations.take() {
        win::set_animations(a, true);
    }
    win::broadcast_theme_change();
    let ok = k.registry.is_empty();
    if ok {
        let _ = std::fs::remove_file(data_dir().join(KEPT));
    } else {
        save_json(KEPT, &k);
    }
    log(&format!("réglages gardés : rendus{}", if ok { "" } else { " en partie" }));
    ok
}

/// Windows s'éteint en pleine partie : il ne laisse que quelques secondes. On remet
/// l'essentiel ; le reste repart de lui-même au prochain démarrage.
pub fn recover_at_shutdown() {
    let Some(mut s) = Session::pending() else { return };
    set_aside(&mut s);
    let failed = restore_lasting(&s);
    log(&format!("  extinction du PC : réglages remis {failed:?}"));
    s = Session { game: s.game, services: s.services, ..Default::default() };
    if !failed.is_empty() {
        return; // le fichier reste : nouvel essai à la prochaine ouverture
    }
    if s.services.is_empty() {
        let _ = std::fs::remove_file(data_dir().join(SESSION));
    } else {
        s.save();
    }
}

/// Remet tout comme avant. Renvoie ce qui n'a pas pu l'être.
/// `live` : la session vient de tourner (on peut rouvrir les applis).
pub fn restore(s: &mut Session, live: bool) -> Vec<String> {
    set_aside(s);
    let mut failed = restore_lasting(s);
    if s.screens && !win::restore_screens() {
        failed.push(mot("le deuxième écran", "the second screen").into());
    }
    if let Some(a) = s.animations_before {
        win::set_animations(a, false);
        win::broadcast_theme_change();
    }
    if s.toasts {
        win::restart_notifications();
    }
    for n in &s.services {
        if !win::start_service_patiently(n) {
            failed.push(dire!("le service {n}", "the {n} service"));
        }
    }
    for p in still_there(&s.slowed) {
        win::set_eco(p.pid, false);
        win::set_priority(p.pid, p.priority);
    }
    for p in still_there(&s.hinted) {
        win::set_memory_priority(p.pid, p.priority);
    }
    if live {
        for c in s.reopen.iter().filter(|c| c.gone()) {
            log(&format!("  {} revient près de l'horloge", c.label));
            win::launch_quietly(&c.path, &c.args);
        }
    }
    let _ = std::fs::remove_file(data_dir().join(SESSION));
    failed
}

/// Au démarrage : répare une session interrompue par un crash ou une coupure.
pub fn recover() -> Option<String> {
    fps::stop_leftover();
    let mut s = Session::pending()?;
    let failed = restore(&mut s, false);
    Some(if failed.is_empty() {
        mot("La dernière partie s'est arrêtée brutalement : tout a été remis comme avant.", "The last session ended abruptly: everything was put back as it was.").into()
    } else {
        dire!("Dernière partie interrompue. Non rétabli : {}.", "Last session interrupted. Not restored: {}.", failed.join(", "))
    })
}

// ───────────────────────── Écran et diagnostic ─────────────────────────

/// Deux résolutions plus légères au plus, au même format que l'écran.
pub fn reduced_modes(cur: Mode, all: &[Mode]) -> Vec<Mode> {
    let ratio = cur.w as f32 / cur.h.max(1) as f32;
    let mut out: Vec<Mode> = vec![];
    for part in [0.84f32, 0.67] {
        let want = cur.h as f32 * part;
        let best = all
            .iter()
            .filter(|m| m.h >= 700 && m.h < cur.h && (m.w as f32 / m.h as f32 - ratio).abs() < 0.03)
            .filter(|m| (m.h as f32 - want).abs() < cur.h as f32 * 0.09)
            .min_by_key(|m| ((m.h as f32 - want).abs() as u32, m.hz.abs_diff(cur.hz)));
        if let Some(b) = best {
            if !out.iter().any(|m| m.h == b.h) {
                out.push(*b);
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    None,
    Refresh(Mode),
    /// Ouvre le ménage du disque, dans les paramètres de Windows.
    Storage,
}

#[derive(Clone, Debug)]
pub struct Advice {
    pub key: &'static str,
    pub text: String,
    pub fix: Fix,
}

/// Ce qui bride vraiment le PC et qu'aucun réglage de jeu ne corrige.
pub fn diagnose() -> Vec<Advice> {
    let mut v = vec![];
    let mut add = |key, text: String, fix| v.push(Advice { key, text, fix });
    if win::on_battery() {
        add("batterie", mot("Le PC est sur batterie : branche-le, sinon il reste bridé.", "The PC is on battery: plug it in, or it stays slowed down.").into(), Fix::None);
    }
    if let Some(cur) = win::current_mode() {
        let best = win::all_modes().into_iter().filter(|m| (m.w, m.h) == (cur.w, cur.h)).max_by_key(|m| m.hz);
        if let Some(b) = best.filter(|b| cur.hz > 1 && b.hz >= cur.hz + 10) {
            add("ecran", dire!("Ton écran tourne à {} Hz alors qu'il peut monter à {} Hz.", "Your screen runs at {} Hz but can go up to {} Hz.", cur.hz, b.hz), Fix::Refresh(b));
        }
    }
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    if let Some((free, _)) = win::disk_free(&format!("{sys}\\")) {
        // Quand la mémoire est pleine, Windows déborde sur le disque : il lui faut de la place.
        if free < 20 << 30 {
            let lettre = sys.trim_end_matches(':');
            add("disque", dire!("Il ne reste que {} sur le disque {lettre}. Windows s'en sert quand la mémoire est pleine.", "Only {} left on drive {lettre}. Windows uses it when memory is full.", gb(free)), Fix::Storage);
        }
    }
    let days = win::uptime().as_secs() / 86_400;
    if days >= 7 {
        add("redemarrage", dire!("Le PC n'a pas redémarré depuis {days} jours : un redémarrage aide.", "The PC has not restarted for {days} days: a restart helps."), Fix::None);
    }
    // Trop petit et figé à la main, le fichier d'échange fait planter les gros jeux.
    let m = win::memory();
    if win::fixed_page_file().is_some_and(|mb| mb < 4096) && m.total < 17 << 30 {
        add("echange", mot("Fichier d'échange trop petit : remets-le en automatique (cherche « performances de Windows », onglet Avancé).", "Page file too small: set it back to automatic (search for “performance of Windows”, Advanced tab).").into(), Fix::None);
    }
    let total = m.total;
    if total > 0 && total < 9 << 30 {
        if ram::slots().is_some_and(|s| s.free > 0) {
            add("barrette", dire!("{} de mémoire, c'est juste pour les jeux récents. Un emplacement est libre : une barrette de plus aiderait.", "{} of memory is tight for recent games. One slot is free: one more stick would help.", gb(total)), Fix::None);
        } else {
            add("memoire", dire!("{} de mémoire : c'est juste pour les jeux récents, ferme tout ce que tu peux.", "{} of memory is tight for recent games: close everything you can.", gb(total)), Fix::None);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(w: u32, h: u32, hz: u32) -> Mode {
        Mode { w, h, hz }
    }

    #[test]
    fn resolutions_proposees() {
        let all = [m(1920, 1080, 144), m(1600, 900, 60), m(1600, 900, 144), m(1280, 720, 144), m(1280, 1024, 60), m(800, 600, 60)];
        assert_eq!(reduced_modes(m(1920, 1080, 144), &all), vec![m(1600, 900, 144), m(1280, 720, 144)]);
        assert!(reduced_modes(m(1366, 768, 60), &[m(1366, 768, 60), m(1024, 768, 60)]).is_empty());
    }

    #[test]
    fn tailles_lisibles() {
        assert_eq!(gb(2_576_980_378), "2,4 Go");
        assert_eq!(gb(300 << 20), "300 Mo");
    }
}
