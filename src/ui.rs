//! La fenêtre : tableau de bord, jeux, réglages, historique et Windows allégé.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::*;

use crate::apps;
use crate::charts::*;
use crate::config::{self, Accent, Config, CustomApp, Options, Profile};
use crate::engine::{diagnose, Closed, gb, strictest, Advice, Engine, Fix, Outcome, Phase, Run, Summary, SPAN};
use crate::games::{self, Game, Store};
use crate::drivers;
use crate::frame;
use crate::health;
use crate::history::{self, Gap, Play, Versuses};
use crate::images::{self, Look};
use crate::limits::{Cause, Limit};
use crate::metrics::Parts;
use crate::theme::{self as t, *};
use crate::tidy::{self, FEATURES};
use crate::trace::Trace;
use crate::upscale::{self, Found};
use crate::art;
use crate::langue::{self, fixe, mot, Langue};
use crate::laptop::{self, Power};
use crate::overlay::{self, Corner, Measure};
use crate::remember;
use crate::update::{self, Etat};
use crate::{ico, metrics, ram, sound, tray, win};

const GAP: f32 = 12.0;
/// Entre deux jeux de la page Jeux : de grandes images, il leur faut un peu plus d'air.
const GRILLE: f32 = 14.0;
/// Taille pour laquelle l'interface est dessinée. Plus grande, tout s'agrandit avec elle.
pub const GRANDE: Vec2 = vec2(1180.0, 800.0);
/// En dessous, le texte deviendrait trop petit.
pub const MINIMUM: Vec2 = vec2(1000.0, 560.0);
pub const TITRE: &str = "Plein Régime";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Accueil,
    Jeux,
    Reglages,
    Historique,
    Windows,
}

enum Modale {
    Bilan(Box<Summary>),
    /// Ce qui a freiné la dernière partie, et quoi faire.
    Frein(Limit),
    Astuces,
    Ajout(Vec<(String, String)>),
    /// Ce qui remplit la mémoire, du plus gros au plus petit.
    Memoire(Vec<Poste>),
    /// Le jeu ne tiendra pas en mémoire : quoi fermer avant de le lancer.
    Place(Box<Place>),
    /// Une partie, depuis l'historique.
    Partie(Box<Play>),
    /// Le jeu choisi, avec et sans boost, mesure par mesure.
    Comparer,
    /// Explications d'un encadré : titre de la fenêtre, puis chaque élément et ce qu'il fait.
    Infos(&'static str, Vec<(&'static str, &'static str)>),
    /// Ce que « Tout régler » va faire, avant de le faire.
    Reparer(health::Todo, Vec<bool>),
    /// Remettre les anciens pilotes de ces appareils.
    Pilotes(Vec<String>),
}

/// Ce que montre la fenêtre d'une partie.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Vue {
    Chiffres,
    Courbes,
    Parts,
}

/// État du PC : ce qui a été vu, et l'étape en cours s'il y en a une.
#[derive(Default)]
struct Sante {
    vu: Option<health::Report>,
    etape: Option<String>,
    /// À dire une fois la réparation finie.
    bilan: Option<String>,
}

/// Ce que demande un jeu, ce qu'il restera, et ce qu'on peut encore fermer.
struct Place {
    jeu: Game,
    run: Run,
    besoin: u64,
    reste: u64,
    liste: Vec<(Fermer, String, u64, bool)>,
}

/// Une ligne du détail de la mémoire.
struct Poste {
    nom: String,
    detail: &'static str,
    taille: u64,
}

#[derive(Clone)]
enum Fermer {
    /// Programme inconnu, à ajouter à la liste : son fichier et son nom.
    Nouveau(String, String),
    /// Appli de la liste, laissée ouverte pour ce jeu : sa clé.
    Connue(String),
}

/// Ce qu'il y a derrière les vitres. Mesuré dans un fil à part, sur quelques traits d'un
/// point d'épaisseur dans la marge des cartes : il n'y a jamais de texte à cet endroit.
#[derive(Default)]
struct Regard {
    /// Vitres de la dernière image. Aucune : il n'y a rien à lire.
    vitres: Vec<Vitre>,
    /// Points d'écran pour un point de dessin.
    echelle: f32,
    /// Page affichée : ses vitres ne sont pas celles d'une autre.
    page: u8,
    /// Dernière image dessinée. Trop vieille, la fenêtre est cachée : on ne lit rien.
    dessine: Option<Instant>,
    /// Dernière image où une page ou une fenêtre de l'appli apparaissait en fondu : juste
    /// après, l'écran ne montre pas encore ce qui vient d'être dessiné.
    agite: Option<Instant>,
    /// Verre en place. S'il change pendant une lecture, elle ne vaut plus rien.
    verre: win::Glass,
    /// Clarté derrière toute la fenêtre, de 0 à 255.
    clarte: Option<f32>,
    /// Clarté derrière chaque vitre de cette page, là où elle a pu être lue.
    clartes: (u8, Vec<Option<f32>>),
}

/// Habillage précédent du jeu affiché, le temps d'un fondu.
const AVANT: &str = "avant";
/// Fond d'une couleur choisie, et celui qu'il remplace, le temps d'un fondu.
const COULEUR: &str = "couleur";
const COULEUR_AVANT: &str = "teinte avant";

#[derive(Clone)]
struct Textures {
    icone: Option<TextureHandle>,
    /// Présent seulement pour le jeu affiché.
    bandeau: Option<TextureHandle>,
    /// Le bandeau n'est qu'un décor : le logo du jeu se pose dessus.
    decor: bool,
    /// Où est le sujet du bandeau, de 0 à 1.
    sujet: [f32; 2],
    fond: TextureHandle,
    givre: TextureHandle,
    accent: Color32,
    haut: [u8; 3],
}

/// Ce que vise le menu du clic droit : un jeu, ou une partie par son rang.
enum Vise {
    Jeu(String),
    Partie(usize),
}

/// Ce qu'il faut pour remettre un jeu retiré de la liste, ou une partie effacée.
enum Retire {
    Partie(usize, Box<Play>),
    /// Ajouté à la main : sa place et sa fiche.
    Ajoute(usize, Box<Game>),
    Trouve(String),
}

pub struct Fenetre {
    cfg: Config,
    jeux: Vec<Game>,
    arrivee: Arc<Mutex<Option<Vec<Game>>>>,
    charge: bool,
    /// Écran gardé de la dernière fois, affiché dès l'ouverture : de quoi le reconnaître
    /// une fois tout relu, et la liste des jeux qui allait avec.
    garde: Option<(remember::Mark, String)>,
    ouverture: Ouverture,
    /// Page affichée du comparatif.
    compare: usize,
    /// Temps de jeu des parties qui ne sont plus dans l'historique.
    effacees: Vec<history::Time>,
    /// Jeux trouvés sur ce PC, y compris ceux retirés de la liste.
    trouves: Vec<Game>,
    /// Dernier jeu retiré, et le message qui propose d'annuler.
    retire: Option<(String, Retire)>,
    looks: HashMap<String, Textures>,
    demande: Sender<(Game, Option<String>, bool)>,
    recu: Receiver<Look>,
    /// Jeux sans image large : on va chercher l'officielle, une fois.
    a_illustrer: Sender<Game>,
    illustres: Receiver<Game>,
    cherches: HashSet<String>,
    /// Lumière en haut, ombre en bas : le relief des boutons.
    modele: TextureHandle,
    /// Dégradé sombre, posé sur l'image du jeu, sous le texte.
    ombre: TextureHandle,
    moteur: Engine,
    conseils: Vec<Advice>,
    resolutions: Vec<win::Mode>,
    parties: Vec<Play>,
    message: Option<String>,
    modale: Option<Modale>,
    /// Menu du clic droit : sur quoi, et où.
    menu: Option<(Vise, Pos2)>,
    modale_a: f64,
    page: Page,
    page_a: f64,
    fond_avant: Option<String>,
    fond_a: f64,
    phase_vue: Phase,
    fermeture: bool,
    /// Fenêtre ouverte à l'image d'avant.
    ouverte: bool,
    /// Taille de la grande fenêtre et plein écran : repris au prochain démarrage.
    fenetre: Option<(f32, f32, bool)>,
    /// « Perso » choisi dans les réglages : les options du boost se montrent une par une.
    perso: bool,
    reduire: bool,
    /// Bilan prêt, montré dès que la fenêtre est de nouveau visible.
    attente: Option<Summary>,
    /// Jeu suivi sans boost en ce moment.
    sans_boost: Option<String>,
    /// Couleur donnée au cadre par Windows.
    cadre: Option<[u8; 3]>,
    /// La barre de titre de Windows est retirée : la nôtre la remplace.
    integree: bool,
    /// Place des boutons de la fenêtre, et bas de la barre : les deux restent utilisables
    /// quand une fenêtre de l'appli est ouverte par-dessus.
    commandes: Rect,
    /// Couleur du fond choisi, uni, et l'accent dont il vient.
    uni: (Accent, Color32),
    /// Flou demandé à Windows le temps d'une fenêtre, en verre net.
    flou_force: bool,
    /// Applis que l'utilisateur a voulu garder ouvertes malgré le manque de mémoire.
    gardees: HashSet<String>,
    /// Jeu montré dans les courbes de l'historique. Vide : celui de l'accueil.
    suivi: Option<String>,
    /// Ce que la fenêtre laisse voir en ce moment : le thème choisi, si Windows le permet.
    verre: win::Glass,
    /// Windows accepte-t-il de flouter ? Relu de temps en temps.
    floutable: Option<(Instant, win::Frost)>,
    regard: Arc<Mutex<Regard>>,
    /// Version plus récente trouvée dans le même dossier.
    recente: Arc<Mutex<Option<(PathBuf, String)>>>,
    /// Version remise à plus tard : on n'en reparle pas avant la prochaine ouverture.
    remise: Option<String>,
    devant: bool,
    /// Ce que Windows fait tourner, lu à l'ouverture de sa page.
    menage: Option<tidy::State>,
    /// Onglet ouvert dans la fenêtre d'une partie.
    vue: Vue,
    /// Applis fermées par le dernier boost, à rouvrir d'un clic.
    fermees: Vec<Closed>,
    /// Message de fin d'une partie trop courte pour avoir sa fenêtre : le bouton s'y met.
    fermees_dit: String,
    /// Petit avis en haut à droite, et quand il est apparu.
    avis: Option<(Instant, &'static str)>,
    sante: Arc<Mutex<Sante>>,
    /// Dernière fois qu'on a regardé si Internet était revenu.
    essai_reseau: Instant,
    /// Techniques d'images trouvées dans le dossier de chaque jeu.
    techniques: Arc<Mutex<HashMap<String, Found>>>,
    /// Comment passer ce portable en mode rapide. Vide sur un PC fixe.
    portable: Option<&'static str>,
}

/// Durée de l'ouverture, écrite une fois dans le journal : de quoi savoir ce qui est lent.
#[derive(Default)]
struct Ouverture {
    fenetre: u128,
    jeux: u128,
    dit: bool,
}

impl Ouverture {
    fn depuis(&self) -> u128 {
        DEBUT.get().map_or(0, |d| d.elapsed().as_millis())
    }

    fn dire(&mut self, gardee: bool) {
        if !std::mem::replace(&mut self.dit, true) {
            let quoi = if gardee { "déjà affichée" } else { "affichée après" };
            config::log(&format!("ouverture : fenêtre {} ms, jeux {} ms, image {} ms ({quoi})", self.fenetre, self.jeux, self.depuis()));
        }
    }
}

/// Lancement de l'appli.
pub static DEBUT: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Pour comparer deux listes de jeux d'un coup.
fn liste_en_texte(l: &[Game]) -> String {
    serde_json::to_string(l).unwrap_or_default()
}

impl Fenetre {
    pub fn new(cc: &eframe::CreationContext, message: Option<String>, reduire: bool) -> Self {
        let mut cfg = Config::load();
        t::install(&cc.egui_ctx);
        sound::ON.store(cfg.sounds, Ordering::Relaxed);
        langue::parler(cfg.language);
        let ctx = cc.egui_ctx.clone();

        let arrivee: Arc<Mutex<Option<Vec<Game>>>> = Default::default();
        {
            let (a, ctx) = (arrivee.clone(), ctx.clone());
            std::thread::spawn(move || {
                let jeux = games::detect();
                *a.lock().unwrap() = Some(jeux);
                ctx.request_repaint();
            });
        }
        // Les images sont préparées à part : la fenêtre ne se fige jamais.
        let (demande, a_faire) = channel::<(Game, Option<String>, bool)>();
        let (envoi, recu) = channel::<Look>();
        {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for (g, img, complet) in a_faire {
                    if envoi.send(images::prepare(&g, img.as_deref(), complet)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }
        let moteur = Engine::default();
        moteur.update(&cfg, &[]);
        let (a_illustrer, liste) = channel::<Game>();
        let (dit, illustres) = channel::<Game>();
        {
            let (ctx, e) = (ctx.clone(), moteur.clone());
            std::thread::spawn(move || {
                for g in liste {
                    // Jamais sur Internet pendant une partie.
                    while e.phase() != Phase::Idle {
                        std::thread::sleep(Duration::from_secs(5));
                    }
                    if art::fetch(&g) {
                        let _ = dit.send(g);
                        ctx.request_repaint();
                    }
                }
            });
        }
        {
            let ctx = ctx.clone();
            let (e, dit) = (moteur.clone(), std::cell::Cell::new(true));
            moteur.observe(move || {
                annoncer(&e, &dit);
                ctx.request_repaint()
            });
            let (e, c) = (moteur.clone(), cc.egui_ctx.clone());
            std::thread::spawn(move || {
                let arret = || {
                    if matches!(e.shown_phase(), Phase::Waiting | Phase::Playing) {
                        e.request_stop();
                        c.request_repaint();
                    }
                };
                pres_de_l_horloge(&e, &c);
                win::listen('B', arret, || config::log("raccourci Ctrl+Alt+B déjà pris par une autre appli"), crate::engine::recover_at_shutdown);
            });
        }
        #[cfg(feature = "demo")]
        let resolutions = vec![win::Mode { w: 1600, h: 900, hz: 60 }, win::Mode { w: 1280, h: 720, hz: 60 }];
        #[cfg(not(feature = "demo"))]
        let resolutions =
            win::current_mode().map(|m| crate::engine::reduced_modes(m, &win::all_modes())).unwrap_or_default();
        let parties = history::load();
        let regard: Arc<Mutex<Regard>> = Default::default();
        {
            let (r, ctx) = (regard.clone(), ctx.clone());
            std::thread::spawn(move || regarder(&r, &ctx));
        }
        ranger_raccourci(&mut cfg);
        if let Some(p) = cfg.previous.take() {
            cfg.save();
            // L'ancienne version vient de se fermer : Windows met un instant à lâcher son fichier.
            std::thread::spawn(move || (0..10).any(|_| {
                std::thread::sleep(Duration::from_secs(3));
                update::ranger(&p, mot("Anciennes versions", "Previous versions"))
            }));
        }
        let recente: Arc<Mutex<Option<(PathBuf, String)>>> = Default::default();
        {
            let (r, e, ctx) = (recente.clone(), moteur.clone(), ctx.clone());
            std::thread::spawn(move || surveiller_versions(&e, &r, &ctx));
        }
        let mut f = Fenetre {
            cfg,
            jeux: vec![],
            arrivee,
            charge: true,
            garde: None,
            ouverture: Ouverture::default(),
            compare: 0,
            effacees: history::older(),
            trouves: vec![],
            retire: None,
            looks: HashMap::new(),
            demande,
            recu,
            a_illustrer,
            illustres,
            cherches: HashSet::new(),
            modele: ctx.load_texture("modele", t::modele(), TextureOptions::LINEAR),
            ombre: ctx.load_texture("ombre", t::ombre_lecture(), TextureOptions::LINEAR),
            moteur,
            conseils: diagnose(),
            resolutions,
            parties,
            message,
            modale: None,
            menu: None,
            modale_a: 0.0,
            page: Page::Accueil,
            page_a: 0.0,
            fond_avant: None,
            fond_a: -10.0,
            phase_vue: Phase::Idle,
            fermeture: false,
            ouverte: false,
            fenetre: None,
            perso: false,
            reduire,
            attente: None,
            sans_boost: None,
            cadre: None,
            integree: false,
            commandes: Rect::NOTHING,
            uni: (Accent::Game, NOIR),
            flou_force: false,
            gardees: HashSet::new(),
            suivi: None,
            verre: win::Glass::Off,
            floutable: None,
            regard,
            recente,
            remise: None,
            devant: false,
            menage: None,
            vue: Vue::Chiffres,
            fermees: vec![],
            fermees_dit: String::new(),
            avis: None,
            sante: Arc::default(),
            essai_reseau: Instant::now(),
            techniques: Default::default(),
            portable: laptop::tip(),
        };
        f.ranger(&ctx, images::prepare(&games::none(), None, true));
        if let Some((l, jeux)) = remember::last(&f.cfg.selected) {
            f.garde = Some((remember::Mark::of(&l), liste_en_texte(&jeux)));
            f.trouves = jeux;
            f.charge = false;
            f.fusionner();
            f.ranger(&ctx, l);
        }
        f.teinter(&ctx);
        tray::show(f.cfg.tray);
        if f.cfg.autostart {
            // Nouvelle version téléchargée : la copie lancée au démarrage suit.
            std::thread::spawn(|| win::set_autostart(true));
        }
        f.verifier_pilotes(&ctx);
        f
    }

    fn ranger(&mut self, ctx: &Context, l: Look) {
        let tex = |n: &str, i: ColorImage| ctx.load_texture(format!("{}:{n}", l.id), i, TextureOptions::LINEAR);
        let x = Textures {
            icone: l.icon.clone().map(|i| tex("icone", i)),
            bandeau: l.hero.clone().map(|i| tex("bandeau", i)),
            decor: l.scene,
            sujet: l.focus,
            fond: tex("fond", l.backdrop.clone()),
            givre: tex("givre", l.frost.clone()),
            accent: l.accent,
            haut: l.top,
        };
        if x.bandeau.is_some() && !l.id.is_empty() {
            // Un seul grand bandeau à la fois en mémoire vidéo, plus l'ancien décor
            // le temps que la vraie image le recouvre.
            self.looks.iter_mut().filter(|(k, _)| *k != AVANT).for_each(|(_, t)| t.bandeau = None);
        }
        self.looks.insert(l.id.clone(), x);
    }

    /// Prépare le fond de la couleur choisie. Avec « Selon le jeu », c'est l'image du jeu.
    fn teinter(&mut self, ctx: &Context) {
        if self.uni.0 == self.cfg.accent {
            return;
        }
        let avant = self.habit().clone();
        self.looks.insert(COULEUR_AVANT.into(), Textures { bandeau: None, ..avant });
        self.fond_avant = Some(COULEUR_AVANT.into());
        self.fond_a = ctx.input(|i| i.time);
        self.uni.0 = self.cfg.accent;
        if self.cfg.accent == Accent::Game {
            return;
        }
        let (fond, givre, uni) = images::teinte(couleur(self.cfg.accent));
        let tex = |n: &str, i: ColorImage| ctx.load_texture(format!("teinte:{n}"), i, TextureOptions::LINEAR);
        let haut = [uni.r(), uni.g(), uni.b()];
        let t = Textures { icone: None, bandeau: None, decor: false, sujet: [0.5; 2], fond: tex("fond", fond), givre: tex("givre", givre), accent: couleur(self.cfg.accent), haut };
        self.looks.insert(COULEUR.into(), t);
        self.uni.1 = uni;
    }

    /// Ce qui habille la fenêtre : la couleur choisie, sinon le jeu affiché.
    fn habit(&self) -> &Textures {
        self.look(if self.uni.0 == Accent::Game { &self.cfg.selected } else { COULEUR })
    }

    fn look(&self, id: &str) -> &Textures {
        self.looks.get(id).unwrap_or_else(|| &self.looks[""])
    }

    fn accent(&self) -> Color32 {
        match self.cfg.accent {
            Accent::Game => self.look(&self.cfg.selected).accent,
            a => couleur(a),
        }
    }

    /// Enregistre et prévient le moteur.
    fn sauver(&mut self) {
        self.cfg.save();
        self.moteur.update(&self.cfg, &self.jeux);
    }

    fn profil(&self) -> Profile {
        self.cfg.profile(&self.cfg.selected)
    }

    fn regler(&mut self, f: impl FnOnce(&mut Profile)) {
        let mut p = self.profil();
        f(&mut p);
        self.cfg.profiles.insert(self.cfg.selected.clone(), p);
        self.sauver();
    }

    fn jeu(&self) -> Option<&Game> {
        self.jeux.iter().find(|g| g.id == self.cfg.selected)
    }

    fn aller(&mut self, ctx: &Context, p: Page) {
        if p == Page::Windows {
            self.menage = Some(tidy::read());
        }
        self.page = p;
        self.menu = None;
        self.page_a = ctx.input(|i| i.time);
    }

    fn choisir(&mut self, ctx: &Context, id: String) {
        if id != self.cfg.selected {
            self.fond_avant = Some(self.cfg.selected.clone());
            self.fond_a = ctx.input(|i| i.time);
            self.cfg.selected = id;
            self.perso = false;
            self.sauver();
            if let Some(g) = self.jeu() {
                self.demander_image(g);
            }
        }
        self.aller(ctx, Page::Accueil);
    }

    fn ouvrir(&mut self, ctx: &Context, m: Modale) {
        self.vue = Vue::Chiffres;
        self.modale = Some(m);
        self.modale_a = ctx.input(|i| i.time);
    }

    /// Une image à soi pour ce jeu, à la place de l'officielle.
    fn changer_image(&mut self, id: &str) {
        let Some(g) = self.jeux.iter().find(|g| g.id == id).cloned() else { return };
        let Some(f) = rfd::FileDialog::new().add_filter("Image", &["jpg", "jpeg", "png", "webp", "bmp"]).pick_file() else { return };
        let mut p = self.cfg.profile(id);
        p.image = Some(f.to_string_lossy().into_owned());
        self.cfg.profiles.insert(id.into(), p);
        self.sauver();
        self.demander_image(&g);
    }

    fn demander_image(&self, g: &Game) {
        let img = self.cfg.profiles.get(&g.id).and_then(|p| p.image.clone());
        let _ = self.demande.send((g.clone(), img, g.id == self.cfg.selected));
    }

    /// Les jeux ajoutés à la main complètent ou corrigent ceux trouvés, et ceux qu'on a
    /// retirés n'y sont plus.
    fn fusionner(&mut self) {
        self.jeux = self.trouves.clone();
        for c in self.cfg.custom_games.clone() {
            if !Path::new(&c.target).is_file() {
                continue;
            }
            let c = Game { protected: games::guarded(&c), ..c };
            match self.jeux.iter_mut().find(|g| g.id == c.id) {
                Some(g) if g.custom => *g = c,
                Some(_) => {}
                None => self.jeux.push(c),
            }
        }
        self.jeux.retain(|g| !self.cfg.hidden_games.contains(&g.id));
        if !self.jeux.iter().any(|g| g.id == self.cfg.selected) {
            self.cfg.selected = self.jeux.first().map(|g| g.id.clone()).unwrap_or_default();
            // Il passe à l'accueil : il lui faut sa grande image, pas seulement sa vignette.
            if let Some(g) = self.jeu() {
                self.demander_image(g);
            }
        }
        self.sauver();
    }

    /// Retire un jeu de la liste, sans toucher au jeu lui-même. Un clic à côté se rattrape :
    /// le message propose d'annuler.
    fn retirer(&mut self, id: &str) {
        let Some(nom) = self.jeux.iter().find(|g| g.id == id).map(|g| g.name.clone()) else { return };
        // Ajouté à la main, il s'oublie. Trouvé tout seul, il reviendrait : on le retient.
        let rang = self.cfg.custom_games.iter().position(|c| c.id == id && !self.trouves.iter().any(|g| g.id == id));
        let quoi = match rang {
            Some(i) => Retire::Ajoute(i, Box::new(self.cfg.custom_games.remove(i))),
            None => {
                self.cfg.hidden_games.insert(id.to_string());
                Retire::Trouve(id.to_string())
            }
        };
        let m = dire!("{nom} retiré de la liste. Le jeu reste installé.", "{nom} removed from the list. The game stays installed.");
        self.message = Some(m.clone());
        self.retire = Some((m, quoi));
        self.fusionner();
    }

    fn annuler_retrait(&mut self) {
        match self.retire.take().map(|r| r.1) {
            Some(Retire::Ajoute(i, g)) => self.cfg.custom_games.insert(i.min(self.cfg.custom_games.len()), *g),
            Some(Retire::Trouve(id)) => {
                self.cfg.hidden_games.remove(&id);
            }
            Some(Retire::Partie(i, p)) => {
                history::put_back(i, *p);
                self.parties = history::load();
                self.message = None;
                return;
            }
            None => {}
        }
        self.remettre();
    }

    fn supprimer_partie(&mut self, rang: usize) {
        let Some((i, p)) = self.parties.get(rang).and_then(history::remove) else {
            self.message = Some(mot("Cette partie n'a pas pu être supprimée.", "This session could not be deleted.").into());
            return;
        };
        self.parties = history::load();
        let m = dire!("Partie de {} du {} supprimée.", "{} session of {} deleted.", p.name, jour(&p.date));
        self.message = Some(m.clone());
        self.retire = Some((m, Retire::Partie(i, Box::new(p))));
    }

    /// Un jeu revenu dans la liste reçoit son décor, s'il ne l'avait pas encore.
    fn remettre(&mut self) {
        self.message = None;
        self.fusionner();
        self.jeux.iter().filter(|g| !self.looks.contains_key(&g.id)).for_each(|g| self.demander_image(g));
    }

    /// Programmes de tous les jeux, même retirés de la liste : jamais proposés à la fermeture.
    fn programmes_des_jeux(&self) -> Vec<String> {
        self.trouves.iter().chain(&self.jeux).flat_map(|g| g.processes.clone()).collect()
    }

    fn choisir_programme(&mut self, ctx: &Context) {
        let Some(p) = rfd::FileDialog::new().set_title(mot("Choisis le programme du jeu", "Choose the game program")).add_filter(mot("Programme", "Program"), &["exe"]).pick_file()
        else {
            return;
        };
        // Déjà trouvé sur ce PC, puis retiré de la liste : il revient tel qu'il était.
        if let Some(id) = games::same(&p, &self.trouves).map(|g| g.id.clone()) {
            self.cfg.hidden_games.remove(&id);
            self.remettre();
            self.choisir(ctx, id);
            return;
        }
        let mut g = games::from_exe(&p);
        // Un jeu connu, installé ailleurs que d'habitude : il garde son nom, son image et ce
        // qu'on sait de son anticheat.
        if let Some(vide) = games::known_for(&p) {
            g.id = vide.id;
            g.name = vide.name;
            g.protected |= vide.protected;
            for n in vide.processes {
                if !g.processes.contains(&n) {
                    g.processes.push(n);
                }
            }
        }
        self.cfg.custom_games.retain(|c| c.id != g.id);
        self.cfg.custom_games.push(g.clone());
        self.fusionner();
        self.demander_image(&g);
        self.choisir(ctx, g.id);
    }

    /// Feu vert avant de lancer : s'il va manquer de la mémoire et qu'on peut encore en
    /// reprendre, on demande d'abord quoi fermer.
    fn lancer(&mut self, ctx: &Context, g: &Game, run: Run) {
        match self.manque(g, run) {
            Some(p) => self.ouvrir(ctx, Modale::Place(Box::new(p))),
            None => self.demarrer(g, run),
        }
    }

    /// Ce qui va manquer, d'après la mémoire que ce jeu a réservée les fois d'avant. Rien si
    /// tout tient, si le jeu tourne déjà, ou s'il n'y a plus rien à fermer qui vaille la peine.
    fn manque(&self, g: &Game, run: Run) -> Option<Place> {
        const PETIT: u64 = 60 << 20;
        const UTILE: u64 = 150 << 20;
        let p = self.profil();
        if !p.options.close_apps || win::running(&g.processes) {
            return None;
        }
        let m = win::memory();
        let besoin = history::wanted(&self.parties, &g.id)?.min(m.total / 10 * 9);
        let (ouvertes, catalogue) = (self.moteur.live.lock().unwrap().sample.apps.clone(), apps::catalog(&self.cfg.custom_apps));
        let ferme = |cle: &str| self.sort_appli(g, cle);
        let reste = m.free + ouvertes.iter().filter(|a| ferme(&a.key).0).map(|a| a.memory).sum::<u64>();
        if reste >= besoin {
            return None;
        }
        let connues = ouvertes.iter().filter(|a| ferme(&a.key) == (false, false)).map(|a| (Fermer::Connue(a.key.clone()), a.label.clone(), a.memory));
        let des_jeux = self.programmes_des_jeux();
        let lourds = metrics::heaviest(&win::usage(), 40);
        let nouvelles = apps::addable(&catalogue, &des_jeux).into_iter().filter_map(|(exe, nom)| {
            let taille = lourds.iter().find(|l| l.0.eq_ignore_ascii_case(&exe))?.1;
            (taille >= UTILE).then(|| (Fermer::Nouveau(exe, nom.clone()), nom, taille))
        });
        let mut liste: Vec<_> = connues.chain(nouvelles).filter(|x| x.2 >= PETIT && !self.gardees.contains(&x.1)).map(|(f, n, t)| (f, n, t, true)).collect();
        liste.sort_by_key(|x| std::cmp::Reverse(x.2));
        liste.truncate(6);
        (liste.iter().map(|x| x.2).sum::<u64>() >= UTILE).then(|| Place { jeu: g.clone(), run, besoin, reste, liste })
    }

    fn demarrer(&mut self, g: &Game, run: Run) {
        self.message = None;
        if health::busy() {
            // Le boost met en pause les téléchargements de Windows : l'installation échouerait.
            self.dire_avis(mot("Installation en cours : booste quand elle est finie.", "Installing: boost once it is done."));
            return;
        }
        self.moteur.start(g.clone(), run);
    }

    // ───────────── Fond et barre du haut ─────────────

    /// Remplit `r` avec une texture calée sur la fenêtre, en fondu depuis la précédente.
    fn tapis(&self, ctx: &Context, r: Rect, rayon: u8, quoi: impl Fn(&Textures) -> TextureId) {
        let e = ctx.screen_rect();
        let uv = Rect::from_min_max(
            pos2((r.left() - e.left()) / e.width(), (r.top() - e.top()) / e.height()),
            pos2((r.right() - e.left()) / e.width(), (r.bottom() - e.top()) / e.height()),
        );
        let p = ctx.layer_painter(LayerId::background());
        let k = ((ctx.input(|i| i.time) - self.fond_a) as f32 / 0.45).clamp(0.0, 1.0);
        let pose = |t: TextureId, c: Color32| p.add(epaint::RectShape::filled(r, CornerRadius::same(rayon), c).with_texture(t, uv));
        // Avec une couleur fixe, changer de jeu ne change pas le fond.
        let avant = self.fond_avant.as_ref().filter(|a| self.uni.0 == Accent::Game || *a == COULEUR_AVANT);
        let Some(a) = avant.filter(|_| k < 1.0) else {
            pose(quoi(self.habit()), Color32::WHITE);
            return;
        };
        pose(quoi(self.look(a)), Color32::WHITE);
        pose(quoi(self.habit()), Color32::WHITE.gamma_multiply(k));
        ctx.request_repaint();
    }

    /// Thème classique, fond net : la couleur choisie, unie, ou l'image du jeu en entier.
    fn fond_net(&self, ctx: &Context) {
        let e = ctx.screen_rect();
        let p = ctx.layer_painter(LayerId::background());
        if self.uni.0 != Accent::Game {
            p.rect_filled(e, 0.0, self.uni.1);
            return;
        }
        let t = self.look(&self.cfg.selected);
        let vraie = t.bandeau.as_ref().filter(|_| !t.decor);
        let k = ctx.animate_bool_with_time(Id::new(("fond net", &self.cfg.selected)), vraie.is_some(), 0.4);
        if k < 1.0 {
            self.tapis(ctx, e, 0, |t| t.fond.id());
        }
        let Some(b) = vraie else { return };
        let [x, y, l, h] = images::framing([e.width(), e.height()], [b.size_vec2().x, b.size_vec2().y], t.sujet);
        let coupe = Rect::from_min_size(pos2(x, y), vec2(l, h));
        p.add(epaint::RectShape::filled(e, 0.0, Color32::WHITE.gamma_multiply(k)).with_texture(b.id(), coupe));
        // Assez sombre pour que les cartes s'en détachent.
        p.rect_filled(e, 0.0, Color32::from_black_alpha((96.0 * k) as u8));
    }

    fn fond(&self, ctx: &Context) {
        let e = ctx.screen_rect();
        if self.verre == win::Glass::Off {
            return if self.cfg.frosted { self.tapis(ctx, e, 0, |t| t.fond.id()) } else { self.fond_net(ctx) };
        }
        // Rien d'autre que la vitre : derrière, c'est le Bureau.
        #[cfg(feature = "demo")]
        faux_bureau(ctx);
        ctx.layer_painter(LayerId::background()).rect_filled(e, 0.0, Color32::from_black_alpha((255.0 * TEINTE) as u8));
    }

    /// Met la fenêtre en accord avec le thème choisi et ce que Windows permet maintenant.
    fn vitrer(&mut self) {
        use win::Glass;
        let (t, ok) = self.floutable.filter(|f| f.0.elapsed() < Duration::from_secs(2)).unwrap_or_else(|| (Instant::now(), win::frost()));
        self.floutable = Some((t, ok));
        let voulu = match (self.cfg.glass, self.cfg.frosted && ok == win::Frost::Yes) {
            (false, _) => Glass::Off,
            (_, true) => Glass::Frosted,
            _ => Glass::Clear,
        };
        if voulu == self.verre {
            return;
        }
        // Rien : la fenêtre n'existe pas encore tout à fait, ce sera pour l'image suivante.
        let Some(accepte) = win::set_glass(TITRE, voulu) else { return };
        config::log(&format!("verre : {voulu:?}{}", if accepte { "" } else { ", refusé par Windows" }));
        self.verre = voulu;
        self.flou_force = false;
        self.cadre = None;
        let mut g = self.regard.lock().unwrap();
        *g = Regard { verre: voulu, agite: Some(Instant::now()), ..Default::default() };
    }

    /// Page affichée, telle que le fil qui mesure la reconnaît.
    fn ecran(&self) -> u8 {
        self.page as u8
    }

    /// Fumée de toutes les vitres, puis de chacune, dans l'ordre où elles sont dessinées.
    fn fumees(&self, phase: Phase) -> (f32, Vec<f32>) {
        // Sans flou, un texte clair peut passer derrière le nôtre sans qu'on l'ait mesuré.
        let mini = if self.verre == win::Glass::Clear { 0.62 } else { 0.14 };
        // Pendant un boost l'écran n'est pas lu : on fait comme s'il était tout blanc.
        if phase != Phase::Idle {
            return (fumee_pour(255.0, mini), vec![]);
        }
        let g = self.regard.lock().unwrap();
        let tout = fumee_pour(g.clarte.unwrap_or(170.0), mini);
        let une = |c: &Option<f32>| c.map_or(tout, |c| fumee_pour(c, mini));
        (tout, if g.clartes.0 == self.ecran() { g.clartes.1.iter().map(une).collect() } else { vec![] })
    }

    /// Dit au fil qui mesure où regarder, une fois l'image dessinée. Nulle part pendant un
    /// boost, pour que rien ne lise l'écran à côté d'un jeu, ni sous une fenêtre de l'appli.
    fn viser(&self, ctx: &Context, phase: Phase) {
        let rien = self.verre == win::Glass::Off || phase != Phase::Idle || self.modale.is_some();
        let mut g = self.regard.lock().unwrap();
        g.vitres = if rien { vec![] } else { vitres(ctx) };
        g.echelle = ctx.pixels_per_point();
        g.page = self.ecran();
        g.dessine = Some(Instant::now());
        if rien || ctx.input(|i| i.time) - self.page_a < 0.4 {
            g.agite = g.dessine;
        }
    }

    /// La barre a-t-elle son panneau ? Oui, dès que rien ne garantit un fond calme.
    fn barre_vitree(&self) -> bool {
        self.verre != win::Glass::Off || !self.cfg.frosted
    }

    /// Réduire, agrandir, fermer. À appeler là où ces boutons sont dessinés.
    fn commandes(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let maxi = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        match boutons_fenetre(ui, maxi) {
            Some(0) => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            Some(1) => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maxi)),
            Some(_) => ctx.send_viewport_cmd(ViewportCommand::Close),
            None => {}
        }
    }

    /// Une zone qu'on attrape pour déplacer la fenêtre. Deux clics l'agrandissent, comme une
    /// barre de titre ordinaire.
    fn poignee(&self, ui: &Ui, zone: Rect) {
        let ctx = ui.ctx();
        let r = ui.interact(zone, Id::new("poignée"), Sense::click_and_drag());
        if r.double_clicked() {
            let maxi = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maxi));
        } else if r.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    fn barre(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        // Dessous d'abord : les onglets et les boutons passent avant.
        self.poignee(ui, Rect::from_min_max(ctx.screen_rect().min, pos2(ctx.screen_rect().right(), r.bottom() + 6.0)));
        let bord = if self.barre_vitree() { 14.0 } else { 0.0 };
        if bord > 0.0 {
            verre(ui.painter(), &ctx, r.expand2(vec2(0.0, 6.0)), 28);
        }
        let mut g = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(bord, 0.0))).layout(Layout::left_to_right(Align::Center)));
        logo(&mut g, self.accent());
        g.label(RichText::new(TITRE).font(gras(SECTION)).color(BLANC));
        g.label(RichText::new(version()).font(corps(PETIT)).color(discret()));

        let pages = [
            (Page::Accueil, ico::HOUSE, mot("Accueil", "Home")),
            (Page::Jeux, ico::LAYOUT_GRID, mot("Jeux", "Games")),
            (Page::Reglages, ico::SLIDERS_HORIZONTAL, mot("Réglages", "Settings")),
            (Page::Historique, ico::HISTORY, mot("Historique", "History")),
            (Page::Windows, ico::FEATHER, "Windows"),
        ];
        let choix = pages.map(|p| (p.1, p.2.to_string()));
        let actuel = pages.iter().position(|p| p.0 == self.page).unwrap_or(0);
        let mut m = ui.new_child(
            UiBuilder::new().max_rect(Rect::from_center_size(r.center(), vec2(640.0, 44.0))).layout(Layout::top_down(Align::Center)),
        );
        if let Some(i) = segments(&mut m, "pages", &choix, actuel, GRAND_H) {
            self.aller(&ctx, pages[i].0);
        }
        let mut d = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(bord * 0.7, 0.0))).layout(Layout::right_to_left(Align::Center)));
        let avant = d.cursor().right();
        self.commandes(&mut d);
        self.commandes = Rect::from_min_max(pos2(d.min_rect().left(), r.top()), pos2(avant, r.bottom()));
        let aide = if self.overlay_permis() { mot("Réduire en overlay", "Shrink to overlay") } else { mot("Réduire. L'overlay est coupé sur Valorant.", "Minimize. The overlay is off on Valorant.") };
        if rond(&mut d, ico::PICTURE_IN_PICTURE_2, aide, Genre::Verre).clicked() {
            self.passer_en_overlay(&ctx);
        }
    }

    /// Range l'appli près de l'horloge : le boost et les mesures continuent.
    fn se_ranger(&mut self) {
        self.noter_taille();
        win::hide(TITRE);
        if !self.cfg.tray_told {
            self.cfg.tray_told = true;
            self.cfg.save();
            tray::say(TITRE, mot("L'appli reste ici. Clic droit pour booster ou quitter.", "The app stays here. Right-click to boost or quit."));
        }
        // Cachée, elle n'a plus besoin de sa mémoire : elle la rend au PC.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(1500));
            if win::hidden(TITRE) {
                win::trim_memory(std::process::id());
            }
        });
    }

    /// La prochaine ouverture reprendra cette taille de fenêtre.
    fn noter_taille(&mut self) {
        self.cfg.window = self.fenetre.or(self.cfg.window);
        self.cfg.save();
    }

    /// Une grande fenêtre agrandit tout. Une fenêtre basse ne réduit rien : la page
    /// défile, et le texte reste lisible.
    fn ajuster_zoom(&self, ctx: &Context) {
        let z = ctx.zoom_factor();
        let t = ctx.screen_rect().size() * z;
        let voulu = (t.x / GRANDE.x).min((t.y / GRANDE.y).max(1.0)).clamp(MINIMUM.x / GRANDE.x, 1.6);
        // La taille choisie dans les réglages, tant que toute la largeur reste visible.
        let voulu = (voulu * self.cfg.scale as f32 / 100.0).min(t.x / MINIMUM.x).max(0.76);
        // Par paliers, pour ne pas redessiner toutes les lettres à chaque pixel.
        let voulu = (voulu * 50.0 + 0.01).floor() / 50.0;
        if (voulu - z).abs() > 0.005 && t.x > 100.0 {
            ctx.set_zoom_factor(voulu);
        }
    }

    /// La fenêtre s'efface et l'overlay prend sa place. Sur Valorant, sauf s'il y est
    /// autorisé, l'appli se range seulement.
    fn passer_en_overlay(&mut self, ctx: &Context) {
        overlay::ask(self.overlay_permis() && !self.moteur.barred());
        if self.cfg.tray {
            self.se_ranger();
        } else {
            self.noter_taille();
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }

    fn overlay_permis(&self) -> bool {
        self.cfg.overlay_valorant || !self.jeu().is_some_and(strictest)
    }

    /// Carte à sa place, avec le court fondu de la page. Renvoie la hauteur que son
    /// contenu demande, marges comprises.
    fn bloc(&mut self, ui: &mut Ui, r: Rect, f: impl FnOnce(&mut Self, &mut Ui)) -> f32 {
        let mut c = ui.new_child(UiBuilder::new().max_rect(r));
        c.multiply_opacity(fondu(ui.ctx(), self.page_a));
        carte(&mut c, r, |ui| {
            f(self, ui);
            ui.min_rect().height()
        }) + HAUT + MARGE
    }

    /// Bande fine : message ou conseil. Renvoie (action choisie, bande fermée).
    fn bande(ui: &mut Ui, ico: &str, s: &str, action: &str, fermer: &str) -> (bool, bool) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
        verre(ui.painter(), ui.ctx(), r, 24);
        let mut c = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(MARGE, 7.0))).layout(Layout::right_to_left(Align::Center)));
        let ferme = bouton(&mut c, "", fermer, Genre::Verre, BOUTON_H, true).clicked();
        let clic = !action.is_empty() && bouton(&mut c, "", action, Genre::Plein, BOUTON_H, true).clicked();
        c.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if !ico.is_empty() {
                symbole(ui, ico, 17.0, BLANC);
            }
            ui.add(Label::new(RichText::new(s).font(moyen(TEXTE)).color(BLANC)).truncate());
        });
        ui.add_space(GAP - 8.0);
        (clic, ferme)
    }

    /// Bande d'information, sans bouton.
    fn note(ui: &mut Ui, s: &str) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
        verre(ui.painter(), ui.ctx(), r, 24);
        let p = ui.painter();
        p.text(r.left_center() + vec2(MARGE, 0.0), Align2::LEFT_CENTER, s, moyen(TEXTE), BLANC);
        ui.add_space(GAP - 8.0);
    }

    /// Une seule bande à la fois : la nouvelle version d'abord, puis les conseils un par un.
    fn bandes(&mut self, ui: &mut Ui, conseils: bool) {
        if self.message.is_some() {
            return;
        }
        let recente = self.recente.lock().unwrap().clone();
        if let Some((chemin, v)) = recente.filter(|(_, v)| conseils && self.remise.as_ref() != Some(v)) {
            let (ouvrir, plus_tard) = Self::bande(ui, "", &dire!("La version {v} est prête.", "Version {v} is ready."), mot("Mettre à jour", "Update"), mot("Plus tard", "Later"));
            // Elle prend la place de celle-ci, et le raccourci du Bureau la suit.
            if ouvrir {
                self.cfg.previous = std::env::current_exe().ok();
                self.cfg.save();
                if !update::intacte(&chemin) {
                    self.message = Some(mot("Fichier changé depuis sa vérification : non ouvert.", "File changed since it was checked: not opened.").into());
                } else if !win::open_like_user(&chemin) {
                    self.message = Some(mot("Ouverture impossible : lance-la depuis son dossier.", "Could not open it: launch it from its folder.").into());
                }
            }
            if ouvrir || plus_tard {
                self.remise = Some(v);
            }
            return;
        }
        let Some(a) = self.conseils.iter().find(|a| conseils && !self.cfg.hidden_advice.contains(a.key)).cloned() else { return };
        let (action, fermer) = match a.fix {
            Fix::None => ("", mot("Compris", "Got it")),
            Fix::Refresh(_) => (mot("Corriger", "Fix it"), mot("Plus tard", "Later")),
            Fix::Storage => (mot("Faire de la place", "Free up space"), mot("Plus tard", "Later")),
        };
        let (clic, ferme) = Self::bande(ui, "", &a.text, action, fermer);
        match (clic, &a.fix) {
            (true, Fix::Refresh(m)) => {
                if !win::set_mode_permanent(*m) {
                    self.message = Some(mot("L'écran a refusé ce réglage.", "The screen refused this setting.").into());
                }
                self.conseils = diagnose();
            }
            (true, Fix::Storage) => {
                win::launch("ms-settings:storagesense", "");
            }
            _ => {}
        }
        if ferme {
            self.conseils.retain(|x| x.key != a.key);
            // La quantité de mémoire ne changera pas : inutile de le redire. Le reste, si.
            if matches!(a.key, "memoire" | "barrette") {
                self.cfg.hidden_advice.insert(a.key.into());
                self.sauver();
            }
        }
    }

    // ───────────── Accueil ─────────────

    /// Deux colonnes alignées de haut en bas, puis une rangée sur toute la largeur : les applis
    /// à fermer, ou ce qui a été fait pendant une partie.
    fn accueil(&mut self, ui: &mut Ui, g: &Game, phase: Phase) {
        let libre = phase == Phase::Idle;
        self.bandes(ui, libre);
        let ctx = ui.ctx().clone();
        let w = ui.available_width();
        // Chaque rangée a la place d'être lue. Si tout ne tient pas, la page défile.
        let (mut h1, mut h2) = (224.0, 264.0);
        let mut h3 = if libre { hauteur(&ctx, "toutes les applis", 118.0).clamp(118.0, 260.0) } else { hauteur(&ctx, "ce qui a été fait", 190.0) };
        let mut reste = ui.available_height() - h1 - h2 - h3 - 2.0 * GAP;
        // Il manque trois fois rien : on resserre, plutôt que de faire défiler pour ça.
        if (-30.0..0.0).contains(&reste) {
            h1 += (reste * 0.6).floor();
            h2 += (reste * 0.4).floor();
        }
        reste = reste.max(0.0);
        let mut donner = |h: &mut f32, jusqu_a: f32| {
            let plus = (jusqu_a - *h).min(reste).max(0.0).floor();
            *h += plus;
            reste -= plus;
        };
        donner(&mut h1, 246.0);
        donner(&mut h2, 290.0);
        let bas = h3 + 30.0;
        donner(&mut h3, bas);
        donner(&mut h1, 272.0);
        donner(&mut h2, 318.0);
        let (z, _) = ui.allocate_exact_size(vec2(w, h1 + h2 + h3 + 2.0 * GAP), Sense::hover());
        let a = (w * 0.62).round();
        let place = |x: f32, y: f32, l: f32, h: f32| Rect::from_min_size(z.min + vec2(x, y), vec2(l, h));
        let (droite, y2, y3) = (w - a - GAP, h1 + GAP, h1 + h2 + 2.0 * GAP);
        self.heros(ui, place(0.0, 0.0, a, h1), g, phase);
        self.bloc(ui, place(a + GAP, 0.0, droite, h1), |s, ui| s.graphique(ui));
        self.bloc(ui, place(0.0, y2, a, h2), |s, ui| s.direct(ui));
        self.bloc(ui, place(a + GAP, y2, droite, h2), |s, ui| if phase == Phase::Playing { s.images(ui) } else { s.comparatif(ui, g) });
        let r = place(0.0, y3, w, h3);
        if libre {
            self.bloc(ui, r, |s, ui| {
                s.titre_applis(ui, g);
                let dessus = ui.cursor().top() - r.top();
                let liste = s.applis(ui, g, r.bottom() - ui.cursor().top() - 6.0);
                retenir(&ctx, "toutes les applis", dessus + liste + 6.0);
            });
        } else {
            let vu = self.bloc(ui, r, |s, ui| s.rapport(ui, phase));
            retenir(&ctx, "ce qui a été fait", vu);
        }
    }

    /// « Applis à fermer », ce que ça rendra, et de quoi en ajouter une.
    fn titre_applis(&mut self, ui: &mut Ui, g: &Game) {
        let gain = self.gain_applis(g);
        let ajout = entete(ui, mot("Applis à fermer", "Apps to close"), |d| {
            let clic = bouton(d, ico::PLUS, mot("Ajouter une appli", "Add an app"), Genre::Verre, TITRE_H, true).clicked();
            d.add_space(6.0);
            d.label(RichText::new(gain).font(corps(TEXTE)).color(discret()));
            clic
        });
        ui.add_space(2.0);
        if ajout {
            let jeux = self.programmes_des_jeux();
            let l = apps::addable(&apps::catalog(&self.cfg.custom_apps), &jeux);
            self.ouvrir(&ui.ctx().clone(), Modale::Ajout(l));
        }
    }

    fn heros(&mut self, ui: &mut Ui, r: Rect, g: &Game, phase: Phase) {
        let ctx = ui.ctx().clone();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(r));
        ui.multiply_opacity(fondu(&ctx, self.page_a));
        let ui = &mut ui;
        let cr = CornerRadius::same(18);
        ui.painter().add(Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(60) }.as_shape(r, cr));
        let look = self.look(&g.id);
        // Les boutons arrondis vont près du bord ; le texte reste un peu en retrait, et à
        // l'œil tout s'aligne.
        let int = r.shrink(14.0);
        let texte = Rect::from_min_max(r.min + vec2(20.0, 10.0), int.max);
        // En attendant l'image, un fond calme dans la couleur du jeu.
        let bas = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 0.6));
        ui.painter().add(epaint::RectShape::filled(r, cr, Color32::from_gray(150)).with_texture(look.fond.id(), bas));
        let pose = |t: &Textures, k: f32| {
            let Some(tex) = &t.bandeau else { return };
            // L'image est la plus entière possible : seul ce qui dépasse est coupé, et le
            // sujet arrive aux deux tiers de la carte, à côté du texte.
            let [x, y, l, h] = images::framing([r.width(), r.height()], [tex.size_vec2().x, tex.size_vec2().y], t.sujet);
            let coupe = Rect::from_min_size(pos2(x, y), vec2(l, h));
            ui.painter().add(epaint::RectShape::filled(r, cr, Color32::WHITE.gamma_multiply(k)).with_texture(tex.id(), coupe));
        };
        let vraie = look.bandeau.is_some() && !look.decor;
        let k = ctx.animate_bool_with_time(Id::new(("bandeau", &g.id)), vraie, 0.3);
        let kd = ctx.animate_bool_with_time(Id::new(("décor", &g.id)), look.decor, 0.3);
        // La vraie image arrive par-dessus le décor qu'elle remplace.
        if let Some(a) = self.looks.get(AVANT).filter(|a| vraie && a.decor && self.fond_avant.as_deref() == Some(AVANT)) {
            pose(a, 1.0);
        }
        pose(look, if vraie { k } else { kd });
        let voile = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().add(epaint::RectShape::filled(r, cr, Color32::WHITE).with_texture(self.ombre.id(), voile));
        if !vraie && self.looks.contains_key(&g.id) && !g.id.is_empty() {
            let t = (int.height() * 0.5).clamp(64.0, 128.0);
            let c = pos2(r.left() + r.width() * 0.78, r.center().y);
            match &look.icone {
                Some(ic) => Image::new(ic).paint_at(ui, Rect::from_center_size(c, Vec2::splat(t))),
                None => {
                    ui.painter().text(c, Align2::CENTER_CENTER, initiale(&g.name), gras(t), blanc(210));
                }
            }
        }
        ui.painter().rect_stroke(r, cr, Stroke::new(1.0_f32, blanc(38)), StrokeKind::Inside);

        let mut haut = ui.new_child(UiBuilder::new().max_rect(int).layout(Layout::right_to_left(Align::Min)));
        if phase == Phase::Idle && !g.id.is_empty() {
            if bulle(bouton(&mut haut, "", mot("Conseils", "Tips"), Genre::Fume, BOUTON_H, true), mot("Les réglages à choisir dans le jeu.", "The settings to choose in the game.")).clicked() {
                self.chercher_techniques(&ctx, g);
                self.ouvrir(&ctx, Modale::Astuces);
            }
        }

        let mut c = ui.new_child(UiBuilder::new().max_rect(texte).layout(Layout::top_down(Align::Min)));
        c.spacing_mut().item_spacing.y = 6.0;
        // Le texte garde la gauche, l'image reste dégagée à droite.
        c.set_max_width(int.width() * 0.62);
        let (st_since, st_fps, suivie, ferme) = {
            let s = self.moteur.status.lock().unwrap();
            (s.since, s.fps, s.quiet && s.id == g.id && s.since.is_some(), s.leaving)
        };
        // Au repos, rien à signaler : le nom du jeu suffit.
        let etat = match phase {
            Phase::Idle if g.id.is_empty() && !self.charge => None,
            Phase::Idle if g.id.is_empty() => Some(("", mot("Recherche de tes jeux…", "Looking for your games…"))),
            Phase::Idle if suivie => Some(("", mot("Partie sans boost", "Session without boost"))),
            Phase::Idle => None,
            Phase::Boosting => Some(("", mot("Préparation du PC…", "Getting the PC ready…"))),
            Phase::Waiting => Some(("", mot("Boost actif, en attente du jeu", "Boost on, waiting for the game"))),
            Phase::Playing if ferme => Some(("", mot("Jeu fermé, fin du boost…", "Game closed, ending the boost…"))),
            Phase::Playing => Some(("", mot("Boost actif", "Boost on"))),
            Phase::Restoring => Some(("", mot("Remise en état…", "Restoring…"))),
        };
        if let Some((ic, s)) = etat {
            c.horizontal(|ui| {
                if !ic.is_empty() {
                    symbole(ui, ic, 17.0, self.accent());
                }
                ui.label(RichText::new(s).font(moyen(TEXTE)).color(blanc(225)));
            });
        }
        let titre = match (g.id.is_empty(), self.charge) {
            (true, true) => mot("Un instant", "One moment"),
            (true, _) => mot("Aucun jeu trouvé", "No game found"),
            _ => &g.name,
        };
        grand_titre(&mut c, titre);
        let derniere = self.parties.iter().rev().find(|p| p.id == g.id).cloned();
        let ligne = match (phase == Phase::Playing || suivie, st_since) {
            (true, Some(s)) => {
                let s = s.elapsed().as_secs();
                let f = st_fps.map_or(String::new(), |f| dire!(", {f:.0} images/s", ", {f:.0} fps"));
                dire!("En jeu depuis {}{f}", "Playing for {}{f}", history::duration(s))
            }
            _ => match &derniere {
                Some(p) => {
                    let f = p.fps.map_or(String::new(), |f| dire!(", {:.0} images/s", ", {:.0} fps", f.avg));
                    dire!("Dernière partie : {}{f}", "Last session: {}{f}", history::duration(p.secs))
                }
                None if g.id.is_empty() && !self.charge => mot("Ajoute celui que tu veux booster.", "Add the one you want to boost.").into(),
                None => String::new(),
            },
        };
        if !ligne.is_empty() {
            c.label(RichText::new(ligne).font(corps(TEXTE)).color(blanc(215)));
        }
        if let (Phase::Idle, false, Some(f)) = (phase, suivie, derniere.and_then(|p| p.limit)) {
            let s = match f.cause {
                Cause::Cap => mot("Rien ne l'a freinée", "Nothing held it back").to_string(),
                Cause::Game => mot("Pas freinée par le PC", "Not held back by the PC").into(),
                _ => dire!("Freinée par {}", "Held back by {}", f.cause.by()),
            };
            if bouton(&mut c, "", &s, Genre::Fume, BOUTON_H, true).clicked() {
                self.ouvrir(&ctx, Modale::Frein(f));
            }
        }

        const H: f32 = GRAND_H;
        let mut b = ui.new_child(
            UiBuilder::new().max_rect(Rect::from_min_max(pos2(int.left(), int.bottom() - H), int.max)).layout(Layout::left_to_right(Align::Center)),
        );
        b.spacing_mut().item_spacing.x = 10.0;
        match phase {
            Phase::Idle if g.id.is_empty() => {
                if !self.charge && bouton(&mut b, "", mot("Ajouter un jeu", "Add a game"), Genre::Plein, H, true).clicked() {
                    self.choisir_programme(&ctx);
                }
            }
            Phase::Idle => {
                let aide = mot("Prépare le PC pour ce jeu", "Gets the PC ready for this game");
                if bulle(bouton(&mut b, ico::PLAY, mot("Booster", "Boost"), Genre::Plein, H, true), aide).clicked() {
                    self.lancer(&ctx, g, Run::Boost);
                }
            }
            Phase::Waiting | Phase::Playing => {
                if bouton(&mut b, ico::SQUARE, mot("Arrêter", "Stop"), Genre::Plein, H, true).clicked() {
                    self.moteur.request_stop();
                }
                b.label(RichText::new(mot("ou Ctrl + Alt + B, même en jeu", "or Ctrl + Alt + B, even in game")).font(corps(TEXTE)).color(blanc(215)));
            }
            _ => {
                b.add(Spinner::new().size(22.0).color(charte(&ctx).accent));
                b.label(RichText::new(mot("Quelques secondes…", "A few seconds…")).font(corps(TEXTE)).color(blanc(215)));
            }
        }
    }

    /// Une mesure en direct, au choix, et qui s'en sert : le jeu, les applis ou le reste.
    fn direct(&mut self, ui: &mut Ui) {
        const COLONNE: f32 = 150.0;
        let ctx = ui.ctx().clone();
        let vue = self.cfg.watched.min(3);
        let choix = ["RAM", "CPU", "GPU", mot("Disque", "Drive")].map(|n| ("", n.to_string()));
        if let Some(i) = entete(ui, mot("En direct", "Live"), |d| segments(d, "direct", &choix, vue, TITRE_H)) {
            self.cfg.watched = i;
            self.cfg.save();
        }
        let vue = self.cfg.watched.min(3);
        let (pret, points, parts, total) = {
            let l = self.moteur.live.lock().unwrap();
            let points: Vec<_> = l.flow.iter().filter_map(|t| t.parts[vue].map(|q| (t.at.elapsed().as_secs_f32(), [q.game, q.apps, q.other], t.speed))).collect();
            (l.ready, points, l.flow.back().and_then(|t| t.parts[vue]), l.sample.mem.total)
        };
        ui.add_space(6.0);
        let zone = ui.available_rect_before_wrap();
        let mut c = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(zone.min, vec2(COLONNE, zone.height()))).layout(Layout::top_down(Align::Min)));
        c.spacing_mut().item_spacing.y = 4.0;
        let n = parts.map_or("–".into(), |q| format!("{:.0} %", compteur(&c, ("direct", vue), q.total()) * 100.0));
        c.label(RichText::new(n).font(gras(GRAND)).color(BLANC));
        let Some(q) = parts else {
            texte(&mut c, if pret { mot("Windows ne donne pas cette mesure.", "Windows does not give this reading.") } else { mot("Mesure en cours…", "Measuring…") }, corps(PETIT), discret());
            return;
        };
        let cols = part_colors(charte(&ctx).accent);
        if vue < 3 {
            c.add_space(8.0);
            let part = |n: &str, v: f32| format!("{n} {:.0} %", v * 100.0);
            legende(&mut c, &[(part(mot("Jeu", "Game"), q.game), cols[0]), (part(mot("Applis", "Apps"), q.apps), cols[1]), (part(mot("Reste", "Rest"), q.other), cols[2])]);
        }
        if vue == 0 {
            c.add_space(6.0);
            if bulle(bouton(&mut c, "", mot("Détails", "Details"), Genre::Verre, BOUTON_H, true), mot("Détail de la RAM", "RAM details")).clicked() {
                let l = postes(&self.moteur.live.lock().unwrap().sample.mem, &self.cfg, &self.jeux);
                self.ouvrir(&ctx, Modale::Memoire(l));
            }
        }
        // Du disque, Windows ne dit pas à qui : une seule courbe, sans la couleur du jeu.
        let teintes = if vue == 3 { [cols[1]; 3] } else { [cols[0], cols[1], cols[2]] };
        let graphe = Rect::from_min_max(pos2(zone.left() + COLONNE + 12.0, zone.top()), zone.max);
        direct(ui, graphe, &points, SPAN.as_secs_f32(), teintes, |q, debit| {
            let part = |v: f32| {
                let p = format!("{:.0} %", v * 100.0);
                if vue == 0 { format!("{p} ({})", gb((v as f64 * total as f64) as u64)) } else { p }
            };
            if vue == 3 {
                let v = debit / 1e6;
                let v = if v >= 10.0 { format!("{v:.0}") } else { format!("{v:.1}") };
                return dire!("Occupé à {}\n{} Mo/s", "{} busy\n{} MB/s", part(q[2]), if langue::anglais() { v } else { v.replace('.', ",") });
            }
            dire!("Total : {}\nJeu : {}\nApplis : {}\nReste : {}", "Total: {}\nGame: {}\nApps: {}\nRest: {}", part(q.iter().sum()), part(q[0]), part(q[1]), part(q[2]))
        });
    }

    /// Pendant une partie : les images par seconde du moment.
    fn images(&mut self, ui: &mut Ui) {
        titre_carte(ui, mot("Images par seconde", "Frames per second"));
        ui.add_space(6.0);
        let (f, depuis) = {
            let s = self.moteur.status.lock().unwrap();
            (s.fps, s.since.map_or(0, |t| t.elapsed().as_secs()))
        };
        ui.label(RichText::new(f.map_or("–".into(), |f| format!("{f:.0}"))).font(gras(GRAND)).color(BLANC));
        match (f, depuis) {
            (Some(_), _) => {}
            (_, 0..=20) => {
                texte(ui, mot("Mesure en cours…", "Measuring…"), corps(TEXTE), discret());
            }
            _ => {
                texte(ui, mot("Ce jeu ne donne pas de mesure pour l'instant.", "This game gives no reading for now."), corps(TEXTE), discret());
            }
        }
    }

    /// Le jeu affiché, avec et sans boost : une mesure par page, l'écart en grand, et les deux
    /// côte à côte. Tout le reste est dans la fenêtre « Détails ».
    fn comparatif(&mut self, ui: &mut Ui, g: &Game) {
        const COLONNE: f32 = 132.0;
        let ctx = ui.ctx().clone();
        let Versuses { lines, .. } = history::versus(&self.parties, &g.id);
        let titre = mot("Comparatif", "Comparison");
        if lines.iter().all(|l| l.values == [None, None]) {
            titre_carte(ui, titre);
            ui.add_space(6.0);
            texte(ui, mot("Joue 10 min avec boost, 10 min sans, pour comparer.", "Play 10 min with boost, 10 min without, to compare."), corps(TEXTE), discret());
            return;
        }
        let choix = ["FPS", "RAM", mot("Temp.", "Temp.")].map(|n| ("", n.to_string()));
        if let Some(i) = entete(ui, titre, |d| segments(d, "comparatif", &choix, self.compare, TITRE_H)) {
            self.compare = i;
        }
        // Rang de la mesure dans `lines`, son nom, et ce qui vaut une colonne pleine.
        let (rangs, pleine): (&[(usize, &str)], f32) = match self.compare {
            0 => (&[(0, mot("Moyenne", "Average")), (1, mot("Pires moments", "Worst moments"))], 0.0),
            1 => (&[(3, mot("En moyenne", "On average"))], 1.0),
            _ => (&[(4, mot("Au plus chaud", "At the hottest"))], 100.0),
        };
        let l = lines[rangs[0].0];
        ui.add_space(6.0);
        let zone = ui.available_rect_before_wrap();
        let mut c = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(zone.min, vec2(COLONNE, zone.height()))).layout(Layout::top_down(Align::Min)));
        c.spacing_mut().item_spacing.y = 4.0;
        let gros = match l.gap {
            Gap::Missing => "–".into(),
            Gap::Even => fixe("=").into(),
            _ => ecart(rangs[0].0, l.values),
        };
        c.label(RichText::new(gros).font(gras(GRAND)).color(if l.gap == Gap::Worse { alerte() } else { BLANC }));
        let dit = match (l.gap, l.values) {
            (Gap::Missing, [None, _]) => mot("Joue 10 min sans boost", "Play 10 min without boost"),
            (Gap::Missing, _) => mot("Joue 10 min avec boost", "Play 10 min with boost"),
            (Gap::Even, _) => mot("Pas d'écart net", "No clear gap"),
            (Gap::Unsure, _) => mot("À confirmer", "To confirm"),
            (Gap::Better, _) => mot("Mieux avec boost", "Better with boost"),
            (Gap::Worse, _) => mot("Moins bien", "Worse"),
        };
        texte(&mut c, dit, corps(TEXTE), discret());
        let cols = [charte(&ctx).accent, Color32::from_rgb(0xDA, 0xDC, 0xE0)];
        c.add_space(6.0);
        legende(&mut c, &[(mot("Avec boost", "With boost"), cols[0]), (mot("Sans boost", "No boost"), cols[1])]);
        c.add_space(4.0);
        if bouton(&mut c, "", mot("Détails", "Details"), Genre::Verre, BOUTON_H, true).clicked() {
            self.ouvrir(&ctx, Modale::Comparer);
        }
        // La plus grande valeur remplit sa colonne, sauf si l'échelle a une vraie fin.
        let max = if pleine > 0.0 { pleine } else { rangs.iter().flat_map(|r| lines[r.0].values).flatten().fold(1.0, f32::max) };
        let v: Vec<Paire> = rangs.iter().map(|(i, nom)| Paire { nom, valeurs: [1, 0].map(|k: usize| lines[*i].values[k].map(|v| (v / max, chiffre(*i, v)))) }).collect();
        paires(ui, Rect::from_min_max(pos2(zone.left() + COLONNE + 10.0, zone.top()), zone.max), &v, cols);
    }

    /// Ce que mesure le capteur, sa courbe des deux dernières minutes, et si le portable est
    /// bridé : c'est la seule chose à savoir de son mode.
    fn graphique(&mut self, ui: &mut Ui) {
        titre_carte(ui, mot("Température", "Temperature"));
        let (chaleur, vram, serie, carte) = {
            let l = self.moteur.live.lock().unwrap();
            let serie: Vec<(f32, f32)> = l.series.iter().map(|(t, h)| (t.elapsed().as_secs_f32(), h / 100.0)).collect();
            (l.sample.heat, l.sample.vram, serie, l.card.as_ref().map_or(String::new(), |c| c.name.clone()))
        };
        ui.add_space(6.0);
        let haut = ui.cursor().min;
        ui.label(RichText::new(chaleur.map_or("–".into(), |h| format!("{h:.0} °C"))).font(gras(GRAND)).color(BLANC));
        let (s, c) = match chaleur {
            None => (mot("Capteur indisponible", "Sensor not available"), discret()),
            Some(h) if h >= metrics::TOO_HOT => (mot("Trop chaud", "Too hot"), alerte()),
            Some(h) if h >= 75.0 => (mot("Chaud, mais normal en jeu", "Warm, but normal in game"), discret()),
            Some(_) => (mot("Tout va bien", "All good"), discret()),
        };
        texte(ui, s, corps(TEXTE), c);
        let r = ui.max_rect();
        let accent = charte(ui.ctx()).accent;
        if chaleur.is_some() {
            courbe(ui, Rect::from_min_max(pos2(r.left() + 132.0, haut.y + 4.0), pos2(r.right() - 4.0, haut.y + 52.0)), &serie, SPAN.as_secs_f32(), accent);
        }
        let mut bas = r.bottom();
        if let Some((u, t)) = vram {
            bas -= 38.0;
            let mut b = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(r.left(), bas), r.max)));
            let part = u as f32 / t as f32;
            let x = barre(&mut b, "vram", mot("Mémoire vidéo", "Video memory"), &format!("{:.0} %", part * 100.0), part, accent);
            bulle(x, &dire!("{} sur {}", "{} of {}", gb(u), gb(t)));
            bas -= 12.0;
        }
        // Hors du mode rapide du constructeur, ou sur batterie, la carte graphique est bridée.
        let Some(geste) = self.portable else { return };
        let vus = laptop::seen(&self.parties);
        let watts = self.parties.iter().rev().find_map(|p| p.watts);
        let bride = match watts.and_then(|w| Some((w, laptop::power(w, &carte, vus)?))) {
            _ if win::on_battery() => mot("Branche ton PC : sur batterie, il est bridé.", "Plug your PC in: on battery, it is slowed down.").to_string(),
            Some((w, Power::Held)) => dire!("Portable bridé, {w:.0} W sur {:.0}. Mode Performance : {geste}.", "Laptop held back, {w:.0} W of {:.0}. Performance mode: {geste}.", vus.best),
            _ => return,
        };
        let mut b = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(r.left(), ui.cursor().top() + 8.0), pos2(r.right(), bas))).layout(Layout::left_to_right(Align::Min)));
        symbole(&mut b, ico::TRIANGLE_ALERT, 17.0, accent);
        texte(&mut b, &bride, corps(TEXTE), BLANC);
    }

    /// Réglage du boost, au détail : choisi ici, ou déjà différent des deux tout prêts.
    fn au_detail(&self) -> bool {
        self.perso || ![Options::MAX, Options::BALANCED].contains(&self.profil().options)
    }

    fn choix_preset(&mut self, ui: &mut Ui, haut: f32) {
        let choix = [mot("Équilibré", "Balanced"), "Maximum", mot("Perso", "Custom")].map(|n| ("", n.to_string()));
        let actuel = if self.au_detail() { 2 } else { (self.profil().options == Options::MAX) as usize };
        if let Some(i) = segments(ui, "preset", &choix, actuel, haut) {
            self.perso = i == 2;
            if i < 2 {
                self.regler(|p| p.options = if i == 0 { Options::BALANCED } else { Options::MAX });
            }
        }
    }

    fn a_resolution(&self) -> bool {
        config::needs_resolution(&self.cfg.selected) && !self.resolutions.is_empty()
    }

    /// Résolution pendant la partie. Rien si l'écran n'en a pas de plus légère, ou si le jeu a
    /// déjà ce réglage.
    #[allow(clippy::type_complexity)]
    fn choix_resolution(&mut self, ui: &mut Ui) -> Option<Option<(u32, u32)>> {
        if !self.a_resolution() {
            return None;
        }
        let r = self.profil().resolution;
        let mut noms = vec![mot("Normale", "Normal").to_string()];
        noms.extend(self.resolutions.iter().map(|m| format!("{} × {}", m.w, m.h)));
        let actuel = r.and_then(|r| self.resolutions.iter().position(|m| (m.w, m.h) == r)).map_or(0, |i| i + 1);
        let noms: Vec<&str> = noms.iter().map(String::as_str).collect();
        let mut on: Vec<bool> = (0..noms.len()).map(|i| i == actuel).collect();
        let nom = mot("Résolution", "Resolution");
        let change = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.set_min_height(LIGNE_H);
                let dit = ui.painter().layout_no_wrap(nom.into(), moyen(TEXTE), BLANC);
                let (r, _) = ui.allocate_exact_size(vec2(dit.size().x, MENU_H), Sense::hover());
                ui.painter().galley(pos2(r.left(), r.center().y - dit.size().y / 2.0), dit, BLANC);
                deroulant(ui, nom, noms[actuel], LISTE, Coche::Une, &noms, &mut on)
            })
            .inner;
        let i = on.iter().position(|x| *x).unwrap_or(0);
        change.then(|| i.checked_sub(1).map(|i| (self.resolutions[i].w, self.resolutions[i].h)))
    }

    /// Cette appli sera-t-elle fermée au boost, pour ce jeu ? Et le jeu en a-t-il besoin ?
    fn sort_appli(&self, g: &Game, k: &str) -> (bool, bool) {
        let p = self.profil();
        let requis = matches!((g.store, k), (Store::Steam, "steam") | (Store::Epic, "epic"));
        let ferme = apps::catalog(&self.cfg.custom_apps).iter().find(|a| a.key == k).is_some_and(|a| apps::closes(&p, a));
        (ferme && !requis && p.options.close_apps, requis)
    }

    /// Reste-t-elle ouverte pendant le boost de ce jeu, alors qu'elle pourrait se fermer ?
    fn a_fermer(&self, g: &Game, k: &str) -> bool {
        let p = self.cfg.profile(&g.id);
        let requis = matches!((g.store, k), (Store::Steam, "steam") | (Store::Epic, "epic"));
        g.id == self.cfg.selected && !requis && apps::catalog(&self.cfg.custom_apps).iter().any(|a| a.key == k && !apps::closes(&p, a))
    }

    /// Ce que la fermeture rendra, à droite du titre.
    fn gain_applis(&self, g: &Game) -> String {
        let liste = self.moteur.live.lock().unwrap().sample.apps.clone();
        let total: u64 = liste.iter().filter(|r| self.sort_appli(g, &r.key).0).map(|r| r.memory).sum();
        match (liste.is_empty(), self.profil().options.close_apps) {
            (true, _) => String::new(),
            (_, false) => mot("Coupé dans les réglages", "Turned off in settings").into(),
            _ => dire!("{} à récupérer", "{} to free up", gb(total)),
        }
    }

    /// Les applis ouvertes, une pastille chacune. Au-delà de `haut`, la liste défile dans
    /// sa carte, à la molette ou avec sa barre.
    /// Pastilles des applis ouvertes, dans `haut` points au plus. Renvoie la hauteur qu'il
    /// faudrait pour les voir toutes.
    fn applis(&mut self, ui: &mut Ui, g: &Game, haut: f32) -> f32 {
        let liste = self.moteur.live.lock().unwrap().sample.apps.clone();
        let actif = self.profil().options.close_apps;
        if liste.is_empty() {
            texte(ui, mot("Rien de gourmand en arrière-plan.", "Nothing heavy in the background."), corps(TEXTE), discret());
            return 0.0;
        }
        let mut change = None;
        // La barre se loge dans la marge de la carte : les pastilles gardent leur place.
        let zone = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width() + MARGE - 4.0, haut));
        let mut c = ui.new_child(UiBuilder::new().max_rect(zone).layout(Layout::top_down(Align::Min)));
        let vu = ScrollArea::vertical().id_salt("applis").max_height(haut).auto_shrink([false, true]).show(&mut c, |ui| {
            ui.set_max_width(ui.available_width() - MARGE + 4.0);
            // De quoi laisser respirer l'ombre des pastilles, coupée sinon par le défilement.
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(7.0, 8.0);
                for r in &liste {
                    let (ferme, requis) = self.sort_appli(g, &r.key);
                    let mem = if requis { mot("requis par le jeu", "needed by the game").to_string() } else { gb(r.memory) };
                    if pastille(ui, &r.key, fixe(&r.label), &mem, ferme, !requis && actif) {
                        change = Some(r.key.clone());
                    }
                }
            });
            ui.add_space(8.0);
        });
        ui.advance_cursor_after_rect(Rect::from_min_size(zone.min, vec2(1.0, vu.content_size.y.min(haut))));
        if let Some(k) = change {
            self.inverser_appli(&k);
        }
        vu.content_size.y
    }

    /// Change le sort d'une appli au boost, pour le jeu choisi.
    fn inverser_appli(&mut self, cle: &str) {
        self.regler(|p| {
            if !p.flipped_apps.remove(cle) {
                p.flipped_apps.insert(cle.into());
            }
        });
    }

    fn rapport(&mut self, ui: &mut Ui, phase: Phase) {
        let st = self.moteur.status.lock().unwrap();
        let titre = if phase == Phase::Boosting { mot("En train de préparer…", "Getting ready…") } else { mot("Ce qui a été fait", "What was done") };
        entete(ui, titre, |d| {
            if st.free_after > st.free_before + (50 << 20) {
                let s = dire!("{} de mémoire libérés", "{} of memory freed", gb(st.free_after - st.free_before));
                d.label(RichText::new(s).font(fort(TEXTE)).color(BLANC));
            }
        });
        ui.add_space(4.0);
        let par_colonne = st.lines.len().div_ceil(2).max(1);
        ui.columns(2, |c| {
            for (i, l) in st.lines.iter().enumerate() {
                let ui = &mut c[i / par_colonne];
                ui.spacing_mut().item_spacing.y = 9.0;
                ui.horizontal(|ui| {
                    let (ic, ci, ct) = match l.outcome {
                        Outcome::Done => (ico::CHECK, charte(ui.ctx()).accent, BLANC),
                        Outcome::Skipped => (ico::MINUS, discret(), discret()),
                        Outcome::Failed => (ico::TRIANGLE_ALERT, alerte(), BLANC),
                    };
                    symbole(ui, ic, 16.0, ci);
                    texte(ui, &l.text, corps(TEXTE), ct);
                });
            }
        });
    }

    // ───────────── Jeux ─────────────

    fn grille(&mut self, ui: &mut Ui, libre: bool) {
        let ctx = ui.ctx().clone();
        ui.multiply_opacity(fondu(&ctx, self.page_a));
        let w = ui.available_width();
        let n = ((w + GRILLE) / (190.0 + GRILLE)).floor().max(3.0) as usize;
        let l = (w - GRILLE * (n - 1) as f32) / n as f32;
        let h = l * 1.32;
        let total = self.jeux.len() + 1;
        let (z, _) = ui.allocate_exact_size(vec2(w, total.div_ceil(n) as f32 * (h + GRILLE)), Sense::hover());
        let mut choisi = None;
        let mut retire = None;
        let mut ajout = false;
        for i in 0..total {
            let b = Rect::from_min_size(z.min + vec2((i % n) as f32 * (l + GRILLE), (i / n) as f32 * (h + GRILLE)), vec2(l, h));
            if !ui.is_rect_visible(b) {
                continue;
            }
            let id = self.jeux.get(i).map_or("+", |g| g.id.as_str());
            let r = ui.interact(b, Id::new(("tuile", id)), Sense::click());
            let actif = r.hovered() || r.has_focus();
            let cr = CornerRadius::same(16);
            let Some(g) = self.jeux.get(i) else {
                verre(ui.painter(), &ctx, b, 16);
                if actif {
                    ui.painter().rect_stroke(b, cr, Stroke::new(1.0_f32, blanc(110)), StrokeKind::Inside);
                }
                ui.painter().text(b.center() - vec2(0.0, 14.0), Align2::CENTER_CENTER, ico::PLUS, picto(30.0), BLANC);
                ui.painter().text(b.center() + vec2(0.0, 22.0), Align2::CENTER_CENTER, mot("Ajouter un jeu", "Add a game"), fort(TEXTE), BLANC);
                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, mot("Ajouter un jeu", "Add a game")));
                ajout |= r.on_hover_cursor(CursorIcon::PointingHand).clicked();
                continue;
            };
            let x = self.look(&g.id);
            let p = ui.painter();
            p.add(Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(56) }.as_shape(b, cr));
            p.add(epaint::RectShape::filled(b, cr, Color32::WHITE).with_texture(x.fond.id(), Rect::from_min_max(pos2(0.2, 0.0), pos2(0.8, 1.0))));
            // Toujours le logo du jeu, entier : une image large serait coupée ici.
            let ci = Rect::from_center_size(b.center() - vec2(0.0, h * 0.09), Vec2::splat(l * 0.48));
            match &x.icone {
                Some(ic) => Image::new(ic).paint_at(ui, ci),
                None => {
                    p.text(ci.center(), Align2::CENTER_CENTER, initiale(&g.name), gras(l * 0.34), blanc(210));
                }
            }
            // Bas assombri pour le nom, en respectant les coins arrondis.
            let pied = Rect::from_min_max(pos2(b.left(), b.bottom() - 58.0), b.max);
            p.rect_filled(pied, CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 }, Color32::from_black_alpha(150));
            let sel = g.id == self.cfg.selected;
            let trait_ = if sel { Stroke::new(2.0_f32, self.accent()) } else { Stroke::new(1.0_f32, blanc(if actif { 104 } else { 34 })) };
            p.rect_stroke(b, cr, trait_, StrokeKind::Inside);
            let (c1, c2) = (BLANC, blanc(200));
            // Un nom long se réduit un peu avant d'être coupé.
            let place = l - 26.0;
            let entier = [TEXTE, 14.0, PETIT, 12.0].into_iter().map(|t| p.layout_no_wrap(g.name.clone(), fort(t), c1)).find(|x| x.size().x <= place);
            let ga = entier.unwrap_or_else(|| {
                let mut job = text::LayoutJob::simple_singleline(g.name.clone(), fort(PETIT), c1);
                job.wrap = text::TextWrapping::truncate_at_width(place);
                p.layout_job(job)
            });
            let avant: u64 = self.effacees.iter().filter(|e| e.0 == g.id).map(|e| e.2).sum();
            let joue = avant + self.parties.iter().filter(|q| q.id == g.id).map(|q| q.secs).sum::<u64>();
            // Une deuxième ligne seulement si elle dit quelque chose.
            let sous = if joue == 0 { String::new() } else { dire!("{} de jeu", "{} played", history::duration(joue)) };
            let y = b.bottom() - if sous.is_empty() { 29.0 } else { 38.0 };
            p.galley(pos2(b.left() + 14.0, y - ga.size().y / 2.0), ga, c1);
            p.text(pos2(b.left() + 14.0, b.bottom() - 17.0), Align2::LEFT_CENTER, sous, corps(PETIT), c2);
            r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, sel, &g.name));
            let r = r.on_hover_cursor(CursorIcon::PointingHand);
            if r.clicked() && libre {
                sound::play(sound::Sound::Click);
                choisi = Some(g.id.clone());
            }
            if r.secondary_clicked() && libre {
                self.menu = r.interact_pointer_pos().map(|p| (Vise::Jeu(g.id.clone()), p));
            }
            if r.has_focus() && libre && ctx.input(|i| i.key_pressed(Key::Delete)) {
                retire = Some(g.id.clone());
            }
        }
        if let Some((Vise::Jeu(id), ou)) = self.menu.take().filter(|_| libre) {
            let lignes = [
                (ico::TRASH_2, mot("Supprimer", "Remove")),
                (ico::GAMEPAD_2, mot("Charger", "Load")),
                (ico::IMAGE, mot("Changer l'image", "Change the picture")),
                (ico::X, mot("Annuler", "Cancel")),
            ];
            match menu(&ctx, ou, &lignes) {
                None => self.menu = Some((Vise::Jeu(id), ou)),
                Some(Some(0)) => retire = Some(id),
                Some(Some(1)) => choisi = Some(id),
                Some(Some(2)) => self.changer_image(&id),
                Some(_) => {}
            }
        }
        if let Some(id) = retire {
            self.retirer(&id);
        } else if let Some(id) = choisi {
            self.choisir(&ctx, id);
        } else if ajout && libre {
            self.choisir_programme(&ctx);
        }
        if self.charge {
            ui.horizontal(|ui| {
                ui.add(Spinner::new().size(16.0).color(BLANC));
                texte(ui, mot("Recherche de tes jeux…", "Looking for your games…"), corps(TEXTE), BLANC);
            });
        }
    }

    // ───────────── Réglages ─────────────

    /// Deux colonnes qui finissent à la même hauteur : ce jeu et l'overlay, puis l'apparence.
    /// Ce qui vaut pour toute l'appli prend la largeur dessous.
    fn reglages(&mut self, ui: &mut Ui, g: &Game) {
        type Encadre = (&'static str, f32, fn(&mut Fenetre, &mut Ui, &Game));
        let ctx = ui.ctx().clone();
        let w = ui.available_width();
        // L'apparence garde la place de ses couleurs, même dans la plus petite fenêtre.
        let a = (w * 0.62).min(w - GAP - 344.0).round();
        let colonnes: [(f32, f32, &[Encadre]); 2] = [
            (0.0, a, &[("réglages du jeu", 170.0, Self::reglages_jeu), ("overlay", 200.0, Self::reglages_overlay), ("parties", 128.0, |s, ui, _| s.reglages_parties(ui))]),
            (a + GAP, w - a - GAP, &[("appli", 230.0, |s, ui, _| s.reglages_appli(ui)), ("apparence", 330.0, |s, ui, _| s.apparence(ui))]),
        ];
        let haut = |l: &[Encadre]| l.iter().map(|e| hauteur(&ctx, e.0, e.1)).sum::<f32>() + GAP * (l.len() - 1) as f32;
        let total = haut(colonnes[0].2).max(haut(colonnes[1].2));
        let (z, _) = ui.allocate_exact_size(vec2(w, total), Sense::hover());
        for (x, l, encadres) in colonnes {
            let mut y = z.top();
            let reste = total - haut(encadres);
            for (i, (quoi, mini, dessin)) in encadres.iter().enumerate() {
                let h = hauteur(&ctx, quoi, *mini) + if i + 1 == encadres.len() { reste } else { 0.0 };
                let vu = self.bloc(ui, Rect::from_min_size(pos2(z.left() + x, y), vec2(l, h)), |s, ui| dessin(s, ui, g));
                retenir(&ctx, quoi, vu);
                y += h + GAP;
            }
        }
    }

    /// Tout ce qui règle l'overlay.
    fn reglages_overlay(&mut self, ui: &mut Ui, g: &Game) {
        let demande = entete_reglages(ui, "Overlay", bouton_infos);
        let mut infos = vec![(
            mot("L'afficher pendant les parties", "Show it while you play"),
            mot(
                "La souris passe au travers. Mets le jeu en « fenêtré sans bordure » s'il ne se voit pas.",
                "The mouse goes through it. Set the game to borderless if it does not show.",
            ),
        )];
        let mut change = interrupteur(ui, &mut self.cfg.overlay, Ligne { titre: infos[0].0, ..Default::default() });
        if strictest(g) || frame::concerns(g) {
            ui.add_space(4.0);
        }
        if strictest(g) {
            infos.push((
                mot("Aussi sur Valorant, à tes risques", "On Valorant too, at your own risk"),
                mot(
                    "Vanguard, son anticheat, pourrait se tromper et bloquer ton PC pour tous les jeux de Riot. Le compteur du jeu est sans risque : Paramètres, Vidéo, Statistiques.",
                    "Vanguard, its anti-cheat, could get it wrong and block your PC for every Riot game. The game's own counter is risk-free: Settings, Video, Stats.",
                ),
            ));
            let l = Ligne {
                titre: infos[1].0,
                note: mot("Son anticheat peut bloquer tout ton PC", "Its anti-cheat can block your whole PC"),
                hors: !self.cfg.overlay,
                ..Default::default()
            };
            change |= interrupteur(ui, &mut self.cfg.overlay_valorant, l);
        }
        if frame::concerns(g) {
            infos.push((
                mot("Plein écran sans bordure (F11)", "Borderless full screen (F11)"),
                mot(
                    "Le plein écran de Minecraft cache l'overlay. Ici, F11 agrandit la fenêtre à la place du jeu. Tu peux perdre quelques images par seconde.",
                    "Minecraft's own full screen hides the overlay. Here, F11 enlarges the window instead. You may lose a few frames per second.",
                ),
            ));
            let l = Ligne { titre: infos[infos.len() - 1].0, hors: !self.cfg.overlay, ..Default::default() };
            change |= interrupteur(ui, &mut self.cfg.borderless, l);
        }
        ecart_sous_ligne(ui);
        // Trois colonnes de même largeur, ou deux si la carte est trop étroite. Les barres
        // ensemble, les menus ensemble.
        let entre = 26.0;
        let large = ui.available_width() + 1.0 > 3.0 * LISTE_L + 2.0 * entre;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = entre;
            ui.vertical(|ui| {
                nommer(ui, "Position");
                let actuel = Corner::ALL.iter().position(|c| *c == self.cfg.corner).unwrap_or(0);
                if let Some(i) = coins(ui, actuel, Corner::ALL.map(Corner::name)) {
                    self.cfg.corner = Corner::ALL[i];
                    change = true;
                }
            });
            ui.vertical(|ui| {
                ui.set_width(LISTE_L);
                nommer(ui, mot("Taille", "Size"));
                change |= self.overlay_barre(ui, 0);
                ui.add_space(ENTRE);
                nommer(ui, mot("Opacité du fond", "Background opacity"));
                change |= self.overlay_barre(ui, 1);
            });
            if large {
                ui.vertical(|ui| {
                    ui.set_width(LISTE_L);
                    nommer(ui, mot("Mesures", "Readings"));
                    change |= self.overlay_mesures(ui);
                    ui.add_space(ENTRE);
                    nommer(ui, mot("Disposition", "Layout"));
                    change |= self.overlay_disposition(ui);
                });
            }
        });
        if !large {
            ui.add_space(ENTRE);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = entre;
                ui.vertical(|ui| {
                    ui.set_width(LISTE_L);
                    nommer(ui, mot("Mesures", "Readings"));
                    change |= self.overlay_mesures(ui);
                });
                ui.vertical(|ui| {
                    ui.set_width(LISTE_L);
                    nommer(ui, mot("Disposition", "Layout"));
                    change |= self.overlay_disposition(ui);
                });
            });
        }
        vide(ui);
        if change {
            self.sauver();
        }
        if demande {
            self.ouvrir(&ui.ctx().clone(), Modale::Infos("Overlay", infos));
        }
    }

    /// Taille de l'overlay (0) ou opacité de son fond (1).
    fn overlay_barre(&mut self, ui: &mut Ui, quoi: usize) -> bool {
        let (nom, v, bornes) = match quoi {
            0 => (mot("Taille de l'overlay", "Overlay size"), &mut self.cfg.overlay_scale, overlay::SIZES),
            _ => (mot("Opacité du fond", "Background opacity"), &mut self.cfg.overlay_opacity, 0..=100),
        };
        let neuf = glissiere(ui, nom, *v, bornes, 5);
        *v = neuf.unwrap_or(*v);
        neuf.is_some()
    }

    fn overlay_mesures(&mut self, ui: &mut Ui) -> bool {
        let mut on = Measure::ALL.map(|m| self.cfg.shown.contains(&m));
        let vues: Vec<&str> = Measure::ALL.into_iter().zip(on).filter(|x| x.1).map(|x| x.0.short()).collect();
        let resume = if vues.len() == on.len() { mot("Toutes", "All").to_string() } else { vues.join(", ") };
        let change = deroulant(ui, mot("Mesures de l'overlay", "Overlay readings"), &resume, LISTE, Coche::Plusieurs, &Measure::ALL.map(Measure::name), &mut on);
        if change {
            self.cfg.shown = Measure::ALL.into_iter().zip(on).filter(|x| x.1).map(|x| x.0).collect();
        }
        change
    }

    fn overlay_disposition(&mut self, ui: &mut Ui) -> bool {
        let noms = [mot("En ligne", "In a row"), mot("En colonne", "In a column")];
        let mut on = [!self.cfg.overlay_stacked, self.cfg.overlay_stacked];
        let change = deroulant(ui, mot("Disposition de l'overlay", "Overlay layout"), noms[on[1] as usize], LISTE, Coche::Une, &noms, &mut on);
        self.cfg.overlay_stacked = on[1];
        change
    }

    fn reglages_jeu(&mut self, ui: &mut Ui, g: &Game) {
        /// Hors des réglages tout prêts : ces options se choisissent toujours.
        const A_PART: [(&str, &str); 2] = [("Éteindre le deuxième écran", "Turn off the second screen"), ("Fermer les navigateurs d'office", "Force browsers to close")];
        let demande = entete_reglages(ui, "Boost", |d| {
            d.spacing_mut().item_spacing.x = 10.0;
            let clic = bouton_infos(d);
            self.choix_preset(d, TITRE_H);
            clic
        });
        let detail = self.au_detail();
        let mut p = self.profil();
        let avant = p.clone();
        let force = p.force_browsers;
        let o = &mut p.options;
        let (ferme, seul) = (o.close_apps, win::screen_count() < 2);
        // L'explication va dans « Infos », pas au survol.
        let infos = std::cell::RefCell::new(vec![]);
        let l = |titre, dit| {
            infos.borrow_mut().push((titre, dit));
            Ligne { titre, ..Default::default() }
        };
        // Ce qui ne peut pas servir n'est pas montré : la priorité avec un anticheat, le
        // deuxième écran quand il n'y en a qu'un.
        let mut lignes: Vec<(&mut bool, Ligne)> = vec![
            (&mut o.power, l(mot("Alimentation au maximum", "Maximum power"), mot("Le processeur garde sa pleine vitesse.", "The processor keeps its full speed."))),
            (&mut o.close_apps, l(mot("Fermer les applis ouvertes", "Close open apps"), mot("Le plus gros gain quand la mémoire est pleine.", "The biggest gain when memory is full."))),
            (&mut o.slow_background, l(mot("Ralentir ce qui reste ouvert", "Slow down what stays open"), mot("Le jeu passe avant les autres applis.", "The game comes before other apps."))),
            (&mut o.free_memory, l(mot("Mémoire : le jeu d'abord", "Memory: game first"), mot("Le jeu passe avant les programmes de fond.", "The game comes before background programs."))),
            (&mut o.downloads, l(mot("Téléchargements en pause", "Downloads paused"), mot("Ceux de Windows, le temps de la partie.", "Windows downloads, while you play."))),
        ];
        if !g.protected {
            lignes.push((&mut o.priority, l(mot("Priorité haute pour le jeu", "High priority for the game"), mot("Moins de saccades quand le processeur sature.", "Less stutter when the processor is full."))));
        }
        if !seul {
            lignes.push((&mut p.second_screen_off, l(mot("Éteindre le deuxième écran", "Turn off the second screen"), mot("Toute la carte graphique pour le jeu.", "The whole graphics card for the game."))));
        }
        lignes.extend([
            (&mut o.game_mode, l(mot("Mode Jeu, sans capture vidéo", "Game Mode, no video capture"), mot("Coupe l'enregistrement caché de Windows.", "Turns off hidden Windows recording."))),
            (&mut o.gpu, l(mot("Carte graphique puissante", "Powerful graphics card"), mot("Utile sur les PC qui en ont deux.", "Useful on PCs that have two."))),
            (&mut o.services, l(mot("Services Windows en pause", "Windows services paused"), mot("Indexation, préchargement, télémétrie.", "Indexing, preloading, telemetry."))),
            (&mut o.effects, l(mot("Couper les effets de Windows", "Turn off Windows effects"), mot("Transparence et animations.", "Transparency and animations."))),
            (&mut o.notifications, l(mot("Couper les notifications", "Turn off notifications"), mot("Rien ne s'affiche par-dessus le jeu.", "Nothing shows over the game."))),
            // Hors des réglages Équilibré et Maximum : ce qui n'est pas envoyé serait perdu.
            (
                &mut p.force_browsers,
                Ligne { hors: !ferme, note: if force { mot("Un texte non envoyé sera perdu", "Text you have not sent will be lost") } else { "" }, ..l(mot("Fermer les navigateurs d'office", "Force browsers to close"), mot("Même s'ils posent une question. Les onglets reviennent avec « Rouvrir mes applis ».", "Even if they ask a question. Tabs come back with “Reopen my apps”.")) },
            ),
            (&mut o.reopen, Ligne { hors: !ferme, ..l(mot("Rouvrir les applis de fond", "Reopen background apps"), mot("Celles près de l'horloge reviennent seules, sans fenêtre. Les autres : « Rouvrir mes applis ».", "Those near the clock come back alone, without a window. The others: “Reopen my apps”.")) }),
        ]);
        // Ces deux-là ne font partie d'aucun réglage tout prêt : ils se choisissent toujours.
        if !detail {
            lignes.retain(|(_, l)| A_PART.iter().any(|a| mot(a.0, a.1) == l.titre) && !l.hors);
        }
        // Au détail, les options tiennent sur deux colonnes. Sinon il en reste une ou deux, et
        // la résolution se met à côté.
        let droite = if detail { lignes.split_off(lignes.len().div_ceil(2)) } else { vec![] };
        let mut resolution = None;
        let cote = !detail && ui.available_width() > 600.0;
        ui.columns(2, |cols| {
            for (ui, liste) in cols.iter_mut().zip([lignes, droite]) {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (v, l) in liste {
                    interrupteur(ui, v, l);
                }
            }
            if cote {
                resolution = self.choix_resolution(&mut cols[1]);
            }
        });
        if !cote {
            ui.add_space(4.0);
            resolution = self.choix_resolution(ui);
        }
        if p != avant {
            self.regler(|x| *x = p);
        }
        if let Some(r) = resolution {
            self.regler(|p| p.resolution = r);
        }
        if demande {
            let mut l = vec![(mot("Un réglage par jeu", "One setting per game"), mot("Ces choix valent pour le jeu affiché à l'accueil.", "These choices apply to the game on the home page."))];
            if detail {
                l.extend(infos.take());
            } else {
                l.extend([
                    (mot("Maximum", "Maximum"), mot("Ferme les applis choisies, libère la RAM, coupe les effets de Windows. Réglages remis à la fin.", "Closes the chosen apps, frees RAM, turns off Windows effects. Settings restored at the end.")),
                    (mot("Équilibré", "Balanced"), mot("Comme Maximum, sans toucher aux applis, aux services ni aux effets.", "Like Maximum, without touching apps, services or effects.")),
                    (mot("Perso", "Custom"), mot("Tu choisis chaque réglage.", "You choose each setting.")),
                ]);
                l.extend(infos.take().into_iter().filter(|x| A_PART.iter().any(|a| mot(a.0, a.1) == x.0)));
            }
            if self.a_resolution() {
                l.push((mot("Résolution", "Resolution"), mot("Plus basse, le jeu va plus vite. Marche en « plein écran fenêtré ».", "Lower, the game runs faster. Works in borderless full screen.")));
            }
            self.ouvrir(&ui.ctx().clone(), Modale::Infos("Boost", l));
        }
    }

    /// Ce qui vaut pour l'appli elle-même.
    fn reglages_appli(&mut self, ui: &mut Ui) {
        let titre = mot("Général", "General");
        let demande = entete_reglages(ui, titre, bouton_infos);
        ui.spacing_mut().item_spacing.y = 4.0;
        let mut change = false;
        let mut infos = vec![];
        let mut l = |titre, dit| {
            infos.push((titre, dit));
            Ligne { titre, ..Default::default() }
        };
        if interrupteur(ui, &mut self.cfg.autostart, l(mot("Démarrer avec Windows", "Start with Windows"), mot("L'appli s'ouvre sans se montrer, prête à booster.", "The app opens without showing up, ready to boost."))) {
            if win::set_autostart(self.cfg.autostart) {
                change = true;
            } else {
                self.cfg.autostart = !self.cfg.autostart;
                self.message = Some(mot("Windows a refusé de changer le démarrage automatique.", "Windows refused to change automatic startup.").into());
            }
        }
        if interrupteur(ui, &mut self.cfg.tray, l(mot("Rester actif en arrière-plan", "Keep running in the background"), mot("Fenêtre fermée, l'icône reste près de l'horloge. Clic droit pour booster ou quitter.", "With the window closed, the icon stays near the clock. Right-click to boost or quit."))) {
            tray::show(self.cfg.tray);
            change = true;
        }
        let mut icone = self.cfg.shortcut == Some(true);
        if interrupteur(ui, &mut icone, l(mot("Raccourci sur le Bureau", "Desktop shortcut"), mot("Il ouvre toujours ta version la plus récente.", "It always opens your latest version."))) {
            if basculer_raccourci(icone) {
                self.cfg.shortcut = Some(icone);
                change = true;
            } else {
                self.message = Some(mot("Windows a refusé de changer le raccourci du Bureau.", "Windows refused to change the desktop shortcut.").into());
            }
        }
        if interrupteur(ui, &mut self.cfg.sounds, l(mot("Sons", "Sounds"), mot("Clics, début et fin du boost.", "Clicks, start and end of the boost."))) {
            sound::ON.store(self.cfg.sounds, Ordering::Relaxed);
            sound::play(sound::Sound::Toggle);
            change = true;
        }
        if change {
            self.sauver();
        }
        if demande {
            self.ouvrir(&ui.ctx().clone(), Modale::Infos(titre, infos));
        }
    }

    /// Ce qui vaut pour les parties de tous les jeux.
    fn reglages_parties(&mut self, ui: &mut Ui) {
        let titre = mot("Toutes les parties", "Every session");
        let demande = entete_reglages(ui, titre, bouton_infos);
        let mut change = false;
        let garde = mot("Garder les réglages après la partie", "Keep the settings after the session");
        let auto = mot("Booster dès qu'un jeu s'ouvre", "Boost as soon as a game opens");
        ui.spacing_mut().item_spacing.y = 4.0;
        change |= interrupteur(ui, &mut self.cfg.auto_boost, Ligne { titre: auto, ..Default::default() });
        let libre = self.moteur.shown_phase() == Phase::Idle;
        if interrupteur(ui, &mut self.cfg.keep, Ligne { titre: garde, hors: !libre, ..Default::default() }) {
            if !self.cfg.keep && !crate::engine::release_kept() {
                self.message = Some(mot("Retour incomplet : réessaie après un redémarrage.", "Not everything came back: try again after a restart.").into());
            }
            change = true;
        }
        if change {
            self.sauver();
        }
        if demande {
            let infos = vec![
                (auto, mot("Le boost démarre et s'arrête avec le jeu. Coupé, la partie compte « sans boost ».", "The boost starts and stops with the game. When off, the session counts as “without boost”.")),
                (garde, mot("Mode Jeu, capture coupée, carte graphique et effets restent en place, même appli fermée. Coupe l'option pour tout retrouver.", "Game Mode, capture off, graphics card and effects stay in place, even with the app closed. Turn this off to get everything back.")),
            ];
            self.ouvrir(&ui.ctx().clone(), Modale::Infos(titre, infos));
        }
    }

    /// Thème, fond, taille, langue, et les couleurs en colonne à droite.
    fn apparence(&mut self, ui: &mut Ui) {
        entete_reglages(ui, mot("Apparence", "Appearance"), |_| ());
        // Pas d'interrupteur en premier : son vide est rendu ici.
        vide(ui);
        let ctx = ui.ctx().clone();
        let mut change = false;
        // Milieu de chaque barre de choix : la colonne des couleurs s'aligne dessus.
        let milieux = std::cell::RefCell::new(vec![]);
        let nommer_ici = |ui: &mut Ui, nom: &str| {
            if !milieux.borrow().is_empty() {
                ui.add_space(ENTRE);
            }
            nommer(ui, nom);
            milieux.borrow_mut().push(ui.cursor().top() + MENU_H / 2.0);
        };
        let choisir = |ui: &mut Ui, id: &str, nom: &str, choix: &[&str], actuel: usize| {
            nommer_ici(ui, nom);
            let l: Vec<(&str, String)> = choix.iter().map(|c| ("", c.to_string())).collect();
            segments(ui, id, &l, actuel, MENU_H)
        };
        if let Some(i) = choisir(ui, "theme", mot("Thème", "Theme"), &[mot("Classique", "Classic"), mot("Transparent", "See-through")], self.cfg.glass as usize) {
            self.cfg.glass = i == 1;
            change = true;
        }
        if let Some(i) = choisir(ui, "fond", mot("Type de fond", "Background"), &[mot("Flouté", "Blurred"), mot("Net", "Sharp")], !self.cfg.frosted as usize) {
            // Le boost a coupé les effets de Windows : le choix n'aurait aucun effet visible.
            if self.cfg.glass && self.moteur.shown_phase() != Phase::Idle {
                self.dire_avis(mot("Arrête d'abord le boost pour changer le fond.", "Stop the boost first to change the background."));
            } else {
                self.cfg.frosted = i == 0;
                change = true;
            }
        }
        // Pourquoi le flou demandé ne se voit pas, quand c'est le cas.
        if let (true, true, Some((_, f))) = (self.cfg.glass, self.cfg.frosted, self.floutable) {
            use win::Frost;
            let boost = self.moteur.shown_phase() != Phase::Idle;
            let dit = match f {
                Frost::Yes => "",
                Frost::Effects if boost => mot("Flou coupé pendant le boost", "Blur is off during the boost"),
                Frost::Effects => mot("Effets de transparence coupés dans Windows", "Transparency effects are off in Windows"),
                Frost::Saver => mot("L'économiseur de batterie coupe le flou", "Battery saver turns off the blur"),
                Frost::Old => mot("Ce Windows ne sait pas flouter", "This Windows can't blur"),
            };
            if !dit.is_empty() {
                ui.add_space(6.0);
                texte(ui, dit, corps(PETIT), discret());
            }
            ui.spacing_mut().item_spacing.y = 6.0;
            if f == Frost::Effects && !boost && bouton(ui, "", mot("Activer le flou", "Turn on the blur"), Genre::Verre, MENU_H, true).clicked() {
                if !win::allow_effects() {
                    self.message = Some(mot("Windows a refusé ce changement.", "Windows refused this change.").into());
                }
                self.floutable = None;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
        }
        const TAILLES: [u32; 4] = [90, 100, 110, 120];
        let actuel = TAILLES.iter().position(|t| *t == self.cfg.scale).unwrap_or(1);
        let nom = mot("Taille de l'interface", "Interface size");
        nommer_ici(ui, nom);
        let noms = TAILLES.map(|t| format!("{t} %"));
        let mut on: [bool; 4] = std::array::from_fn(|i| i == actuel);
        if deroulant(ui, nom, &noms[actuel], LISTE, Coche::Une, &noms.each_ref().map(String::as_str), &mut on) {
            self.cfg.scale = TAILLES[on.iter().position(|x| *x).unwrap_or(1)];
            change = true;
        }
        if let Some(i) = choisir(ui, "langue", mot("Langue", "Language"), &["Français", "English"], (self.cfg.language == Langue::En) as usize) {
            self.cfg.language = if i == 1 { Langue::En } else { Langue::Fr };
            langue::parler(self.cfg.language);
            // Les conseils et la page Windows sont écrits d'avance : on les redemande.
            self.conseils = diagnose();
            self.menage = None;
            self.sante.lock().unwrap().vu = None;
            self.portable = laptop::tip();
            change = true;
        }
        vide(ui);
        let couleurs = [
            (Accent::Game, mot("Selon le jeu", "From the game")),
            (Accent::Red, mot("Rouge", "Red")),
            (Accent::Orange, mot("Orange", "Orange")),
            (Accent::Green, mot("Vert", "Green")),
            (Accent::Blue, mot("Bleu", "Blue")),
            (Accent::Violet, mot("Violet", "Purple")),
        ];
        let d = ui.max_rect().right();
        // La première couleur en face du thème, la dernière en face de la langue.
        const BILLE: f32 = 34.0;
        let (un, six) = { let m = milieux.borrow(); (m[0], m[m.len() - 1]) };
        let pas = ((six - un) / 5.0).max(BILLE + 4.0);
        let colonne = Rect::from_min_size(pos2(d - BILLE, un - BILLE / 2.0), vec2(BILLE, BILLE + pas * 5.0));
        let mut c = ui.new_child(UiBuilder::new().max_rect(colonne).layout(Layout::top_down(Align::Center)));
        c.spacing_mut().item_spacing.y = pas - BILLE;
        let du_jeu = self.look(&self.cfg.selected).accent;
        for (a, nom) in couleurs {
            let (teinte, signe) = if a == Accent::Game { (du_jeu, ico::GAMEPAD_2) } else { (couleur(a), "") };
            if bille(&mut c, teinte, signe, a == self.cfg.accent, nom) {
                self.cfg.accent = a;
                change = true;
            }
        }
        if change {
            self.teinter(&ctx);
            self.sauver();
        }
    }

    /// Fichier à transmettre en cas de souci. Ni mot de passe, ni nom de fichier personnel.
    fn diagnostic(&self) -> Option<String> {
        let (marque, modele) = laptop::model();
        let mut s = format!("Diagnostic de Plein Régime {}\n\n", env!("CARGO_PKG_VERSION"));
        s += &format!("PC : {marque} {modele}, portable {}\n", win::is_laptop());
        {
            let l = self.moteur.live.lock().unwrap();
            let m = &l.sample;
            s += &format!("Mémoire : {} libres sur {}, barrettes {}\n", gb(m.mem.free), gb(m.mem.total), ram::describe());
            s += &format!("Carte graphique : {:?}\n", l.card);
            s += &format!("Parts mémoire {:?}\nParts processeur {:?}\nParts graphique {:?}\n", m.parts_mem, m.parts_cpu, m.parts_gpu);
            s += &format!("Mémoire vidéo {:?}, température {:?}\n", m.vram, m.heat);
        }
        s += &format!("Écran {:?}, {} écran(s), alimentation {:?}\n", win::current_mode(), win::screen_count(), win::active_power_plan());
        let mut tailles: Vec<(u32, u32)> = win::all_modes().iter().map(|m| (m.w, m.h)).collect();
        tailles.sort_unstable();
        tailles.dedup();
        s += &format!("Résolutions acceptées : {tailles:?}\n\nMémoire la plus utilisée\n");
        for (n, m) in metrics::heaviest(&win::usage(), 20) {
            s += &format!("- {n} : {}\n", gb(m));
        }
        s += "\nWindows allégé\n";
        let e = tidy::read();
        for (f, (on, _)) in FEATURES.iter().zip(&e.features) {
            s += &format!("- {} : {}\n", f.title, if *on { "actif" } else { "coupé" });
        }
        for a in &e.startup {
            s += &format!("- {} au démarrage : {}\n", a.label, if a.on { "oui" } else { "non" });
        }
        s += "\nJeux\n";
        for g in &self.jeux {
            s += &format!("- {} : trouvé {}, protégé {}, programmes {:?}\n", g.name, g.found(), g.protected, g.processes);
        }
        s += "\nJournal\n";
        s += &std::fs::read_to_string(config::data_dir().join(config::LOG)).unwrap_or_default();
        let home = std::env::var("USERPROFILE").ok()?;
        let p = Path::new(&home).join("Downloads").join("PleinRegime-diagnostic.txt");
        std::fs::write(&p, s).ok().map(|_| mot("Téléchargements, PleinRegime-diagnostic.txt", "Downloads, PleinRegime-diagnostic.txt").to_string())
    }

    // ───────────── Historique ─────────────

    /// Là où l'on regarde quand une partie s'est mal passée.
    fn bouton_diagnostic(&mut self, ui: &mut Ui, h: f32) {
        let aide = mot("Un fichier texte, à joindre si tu signales un souci", "A text file, to attach when you report a problem");
        if bulle(bouton(ui, "", mot("Enregistrer un diagnostic", "Save a diagnostic"), Genre::Verre, h, true), aide).clicked() {
            self.message = Some(match self.diagnostic() {
                Some(p) => dire!("Diagnostic enregistré : {p}", "Diagnostic saved: {p}"),
                None => mot("Le diagnostic n'a pas pu être enregistré.", "The diagnostic could not be saved.").into(),
            });
        }
    }

    fn historique(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        if self.parties.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(w, 220.0), Sense::hover());
            self.bloc(ui, r, |s, ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(38.0);
                    ui.label(RichText::new(mot("Pas encore de partie", "No session yet")).font(gras(MOYEN)).color(BLANC));
                    ui.label(RichText::new(mot("Joue avec le boost, ou 10 min sans : tes parties arrivent ici.", "Play with the boost, or 10 min without: your sessions show here.")).font(corps(TEXTE)).color(discret()));
                    ui.add_space(6.0);
                    if bouton(ui, "", mot("Aller à l'accueil", "Go to the home page"), Genre::Verre, BOUTON_H, true).clicked() {
                        s.aller(&ui.ctx().clone(), Page::Accueil);
                    }
                    s.bouton_diagnostic(ui, 38.0);
                });
            });
            return;
        }
        let h1 = 256.0;
        // Repliée, la liste ne garde que son titre et son bouton.
        let lignes = if self.cfg.plays_hidden { 0 } else { self.parties.len().min(40) };
        let h2 = HAUT + TITRE_H + if lignes == 0 { HAUT } else { 36.0 + lignes as f32 * 42.0 + MARGE };
        // Le jeu suivi : celui qu'on a choisi ici, sinon celui de l'accueil, sinon le dernier.
        let mesures = history::measured(&self.parties);
        let suivi = [self.suivi.as_ref(), Some(&self.cfg.selected)].into_iter().flatten().find(|id| mesures.iter().any(|m| m.0 == **id));
        let suivi = suivi.cloned().or_else(|| mesures.first().map(|m| m.0.clone()));
        let hc = if suivi.is_some() { 252.0 + GAP } else { 0.0 };
        let (z, _) = ui.allocate_exact_size(vec2(w, h1 + GAP + hc + h2), Sense::hover());
        if let Some(id) = suivi {
            self.bloc(ui, Rect::from_min_size(pos2(z.left(), z.top() + h1 + GAP), vec2(w, hc - GAP)), |s, ui| s.progression(ui, &id, &mesures));
        }
        let a = (w * 0.44).round();
        self.bloc(ui, Rect::from_min_size(z.min, vec2(a, h1)), |s, ui| s.temps_par_jeu(ui));
        self.bloc(ui, Rect::from_min_size(z.min + vec2(a + GAP, 0.0), vec2(w - a - GAP, h1)), |s, ui| {
            titre_carte(ui, mot("Temps de jeu, 7 derniers jours", "Play time, last 7 days"));
            let v = history::last_week(&s.parties, &win::now());
            let r = ui.available_rect_before_wrap();
            colonnes(ui, r, &v, charte(ui.ctx()).accent, history::duration);
        });
        self.bloc(ui, Rect::from_min_size(z.min + vec2(0.0, h1 + GAP + hc), vec2(w, h2)), |s, ui| s.table(ui, lignes));
    }

    /// Les images par seconde d'un jeu, partie après partie.
    fn progression(&mut self, ui: &mut Ui, id: &str, jeux: &[(String, String)]) {
        let ici = jeux.iter().position(|j| j.0 == id).unwrap_or(0);
        let nom = &jeux[ici].1;
        let noms: Vec<&str> = jeux.iter().map(|j| j.1.as_str()).collect();
        let mut on: Vec<bool> = (0..noms.len()).map(|i| i == ici).collect();
        let autre = entete(ui, mot("Images par seconde", "Frames per second"), |d| {
            if jeux.len() < 2 {
                d.add_space(4.0);
                d.label(RichText::new(nom).font(corps(TEXTE)).color(discret()));
                return false;
            }
            // Seule liste de la page : assez large pour les noms de jeux les plus longs.
            const NOMS_L: f32 = 290.0;
            deroulant(d, mot("Jeu de la courbe", "Game shown"), nom, vec2(NOMS_L, TITRE_H), Coche::Une, &noms, &mut on)
        });
        if autre {
            self.suivi = on.iter().position(|x| *x).map(|i| jeux[i].0.clone());
        }
        let parties = history::progress(&self.parties, id, 24);
        let points: Vec<Point> = parties
            .iter()
            .filter_map(|p| {
                let (f, d) = (p.fps?, &p.date);
                let mode = if p.boosted { mot("avec boost", "with boost") } else { mot("sans boost", "without boost") };
                let duree = history::duration(p.secs);
                let detail = dire!("{}, {duree}, {mode}\n{:.0} images/s, {:.0} au pire", "{}, {duree}, {mode}\n{:.0} fps, {:.0} at worst", jour(d), f.avg, f.low);
                Some(Point { valeur: f.avg, boost: p.boosted, jour: jour(d), detail })
            })
            .collect();
        ui.add_space(4.0);
        let accent = charte(ui.ctx()).accent;
        let r = ui.available_rect_before_wrap();
        let (graphe, bas) = (Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 28.0)), Rect::from_min_max(pos2(r.left(), r.bottom() - 20.0), r.max));
        if points.len() < 2 {
            texte(ui, mot("La courbe commence à la deuxième partie.", "The curve starts with the second session."), corps(TEXTE), discret());
            return;
        }
        progression(ui, graphe, &points, accent);
        let mut l = ui.new_child(UiBuilder::new().max_rect(bas).layout(Layout::left_to_right(Align::Center)));
        l.spacing_mut().item_spacing.x = 14.0;
        reperes(&mut l, &[(mot("Avec boost", "With boost"), true), (mot("Sans boost", "Without boost"), false)], accent);
    }

    fn temps_par_jeu(&mut self, ui: &mut Ui) {
        titre_carte(ui, mot("Temps par jeu", "Time per game"));
        let v = history::by_game(&self.parties, &self.effacees);
        let total: u64 = v.iter().map(|x| x.2).sum();
        // Teintes fixes par jeu, dans l'ordre de leur première partie.
        const TEINTES: [Color32; 6] = [
            Color32::from_rgb(0x33, 0x8C, 0xED),
            Color32::from_rgb(0xE7, 0x66, 0x24),
            Color32::from_rgb(0x00, 0xA8, 0x88),
            Color32::from_rgb(0xD2, 0x8E, 0x05),
            Color32::from_rgb(0xE2, 0x4D, 0x8B),
            Color32::from_rgb(0x98, 0x87, 0xEF),
        ];
        let mut ordre: Vec<&str> = vec![];
        for id in self.effacees.iter().map(|e| &e.0).chain(self.parties.iter().map(|p| &p.id)) {
            if !ordre.contains(&id.as_str()) {
                ordre.push(id);
            }
        }
        let teinte = |id: &str| TEINTES.get(ordre.iter().position(|o| *o == id).unwrap_or(9)).copied().unwrap_or(blanc(120));
        let part = |s: u64| s as f32 / total.max(1) as f32;
        let mut l: Vec<(String, u64, Color32)> = v.iter().take(4).map(|x| (x.1.clone(), x.2, teinte(&x.0))).collect();
        let reste: u64 = v.iter().skip(4).map(|x| x.2).sum();
        if reste > 0 {
            l.push((mot("Autres jeux", "Other games").into(), reste, blanc(120)));
        }
        let zone = ui.available_rect_before_wrap();
        let mut g = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(zone.min + vec2(0.0, 6.0), vec2(172.0, 172.0))));
        let s: Vec<Slice> = l.iter().map(|x| Slice { name: mot("Part", "Share"), value: part(x.1), color: x.2 }).collect();
        donut(&mut g, "jeux", 168.0, &s, &history::duration(total), mot("au total", "in total"));
        let mut d = ui.new_child(
            UiBuilder::new().max_rect(Rect::from_min_max(zone.min + vec2(196.0, 14.0), zone.max)).layout(Layout::top_down(Align::Min)),
        );
        for (nom, secs, c) in &l {
            let (r, _) = d.allocate_exact_size(vec2(d.available_width(), 26.0), Sense::hover());
            let p = d.painter();
            p.rect_filled(Rect::from_center_size(pos2(r.left() + 5.0, r.center().y), Vec2::splat(10.0)), CornerRadius::same(3), *c);
            let v = p.text(r.right_center(), Align2::RIGHT_CENTER, history::duration(*secs), fort(TEXTE), BLANC);
            let mut job = text::LayoutJob::simple_singleline(nom.clone(), corps(TEXTE), BLANC);
            job.wrap = text::TextWrapping::truncate_at_width(v.left() - r.left() - 30.0);
            let ga = p.layout_job(job);
            p.galley(pos2(r.left() + 19.0, r.center().y - ga.size().y / 2.0), ga, BLANC);
        }
    }

    fn table(&mut self, ui: &mut Ui, lignes: usize) {
        let w = ui.available_width();
        // Position de chaque colonne, en part de la largeur.
        let x = [0.0, 0.245, 0.37, 0.455, 0.555, 0.645, 0.72, 0.805].map(|f| f * w);
        let mut ouvrir = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let total = self.parties.len();
        let titre = if total > 40 { mot("Les 40 dernières parties", "Last 40 sessions") } else { mot("Parties", "Sessions") };
        let action = if self.cfg.plays_hidden { mot("Afficher", "Show") } else { mot("Masquer", "Hide") };
        let bascule = entete(ui, titre, |d| {
            let clic = bouton(d, "", action, Genre::Verre, TITRE_H, true).clicked();
            self.bouton_diagnostic(d, TITRE_H);
            clic
        });
        if bascule {
            self.cfg.plays_hidden = !self.cfg.plays_hidden;
            self.cfg.save();
        }
        if lignes == 0 {
            return;
        }
        ui.add_space(6.0);
        let (haut, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        for (i, t) in [mot("Jeu", "Game"), "Date", mot("Durée", "Length"), "Mode", mot("Images/s", "FPS"), mot("Pires", "Worst"), mot("Chaleur", "Heat"), mot("Frein", "Limit")].iter().enumerate() {
            ui.painter().text(pos2(haut.left() + x[i], haut.center().y), Align2::LEFT_CENTER, *t, moyen(PETIT), discret());
        }
        let libre = self.moteur.shown_phase() == Phase::Idle;
        let visee = match &self.menu {
            Some((Vise::Partie(i), _)) => Some(*i),
            _ => None,
        };
        let mut menu_ici = None;
        for (rang, p) in self.parties.iter().enumerate().rev().take(lignes) {
            let (r, ligne) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
            if ligne.secondary_clicked() && libre {
                menu_ici = ligne.interact_pointer_pos().map(|p| (Vise::Partie(rang), p));
            }
            // La ligne visée s'éclaire : on voit quelle partie va partir.
            if visee == Some(rang) || visee.is_none() && ligne.hovered() {
                ui.painter().rect_filled(r.expand2(vec2(8.0, -1.0)), CornerRadius::same(10), blanc(if visee.is_some() { 26 } else { 12 }));
            }
            // Toute la ligne se clique : la flèche le dit.
            let k = if ligne.hovered() { BLANC } else { discret() };
            icone(ui.painter(), r.right() - 18.0, r.center().y, ico::CHEVRON_RIGHT, 18.0, k);
            if ligne.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                sound::play(sound::Sound::Click);
                ouvrir = Some(p.clone());
            }
            let q = ui.painter();
            q.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, blanc(20)));
            let y = r.center().y;
            let mut job = text::LayoutJob::simple_singleline(p.name.clone(), fort(TEXTE), BLANC);
            job.wrap = text::TextWrapping::truncate_at_width(x[1] - 12.0);
            let ga = q.layout_job(job);
            q.galley(pos2(r.left(), y - ga.size().y / 2.0), ga, BLANC);
            let d = &p.date;
            let c = [
                dire!("{} à {:02} h {:02}", "{}, {}:{:02}", jour(d), d.h, d.mi),
                history::duration(p.secs),
                if p.boosted { mot("Avec boost", "With boost").into() } else { mot("Sans boost", "No boost").into() },
                p.fps.map_or("–".into(), |f| format!("{:.0}", f.avg)),
                p.fps.map_or("–".into(), |f| format!("{:.0}", f.low)),
                p.heat.map_or("–".into(), |h| format!("{h:.0} °C")),
                p.limit.as_ref().map_or("–".into(), |l| l.cause.label().to_string()),
            ];
            for (i, s) in c.iter().enumerate() {
                q.text(pos2(r.left() + x[i + 1], y), Align2::LEFT_CENTER, s, corps(TEXTE), if i == 3 { BLANC } else { blanc(215) });
            }
        }
        if menu_ici.is_some() {
            self.menu = menu_ici;
        }
        if let Some((Vise::Partie(rang), ou)) = self.menu.take().filter(|_| libre) {
            match menu(ui.ctx(), ou, &[(ico::TRASH_2, mot("Supprimer", "Delete")), (ico::X, mot("Annuler", "Cancel"))]) {
                None => self.menu = Some((Vise::Partie(rang), ou)),
                Some(Some(0)) => self.supprimer_partie(rang),
                Some(_) => {}
            }
        }
        if let Some(p) = ouvrir {
            self.ouvrir(&ui.ctx().clone(), Modale::Partie(Box::new(p)));
        }
    }

    // ───────────── Windows allégé ─────────────

    fn windows(&mut self, ui: &mut Ui, libre: bool) {
        // Le boost range et remet lui aussi des services : jamais les deux à la fois.
        if !libre {
            Self::note(ui, mot("Bloqué pendant le boost.", "Locked during the boost."));
            ui.disable();
        }
        let ctx = ui.ctx().clone();
        let mut etat = self.menage.take().unwrap_or_else(tidy::read);
        // Un réglage changé dans Windows se voit ici au retour dans l'appli.
        if ctx.input(|i| i.raw.events.iter().any(|e| matches!(e, Event::WindowFocused(true)))) {
            etat = tidy::read().in_order_of(&etat);
        }
        let w = ui.available_width();
        // La page tient dans la fenêtre : une longue liste défile dans son encadré.
        let h0 = hauteur(&ctx, "état du pc", 154.0);
        let h1 = hauteur(&ctx, "alléger", 82.0);
        let dessus = h0 + GAP + h1 + GAP;
        let h2 = hauteur(&ctx, "windows", 380.0).min((ui.available_height() - dessus).floor().max(230.0));
        let (z, _) = ui.allocate_exact_size(vec2(w, dessus + h2), Sense::hover());
        let a = ((w - GAP) * 0.5).round();
        let mut change = false;
        let vu = self.bloc(ui, Rect::from_min_size(z.min, vec2(w, h0)), |s, ui| s.etat_pc(ui));
        retenir(&ctx, "état du pc", vu);
        let vu = self.bloc(ui, Rect::from_min_size(z.min + vec2(0.0, h0 + GAP), vec2(w, h1)), |s, ui| change |= s.windows_haut(ui, &etat));
        retenir(&ctx, "alléger", vu);
        let h1 = dessus - GAP;
        // Au survol, seulement ce que l'élément prend. Les explications sont dans « Infos ».
        let poids = |m: u64| if m > 0 { dire!("{} de mémoire", "{} of memory", gb(m)) } else { String::new() };
        let (mut un, mut deux) = (0.0, 0.0);
        self.bloc(ui, Rect::from_min_size(z.min + vec2(0.0, h1 + GAP), vec2(a, h2)), |s, ui| {
            let titre = mot("Fonctions de Windows", "Windows features");
            if entete(ui, titre, bouton_infos) {
                s.ouvrir(&ctx, Modale::Infos(titre, FEATURES.iter().map(|f| (fixe(f.title), fixe(f.detail))).collect()));
            }
            un = defiler(ui, "fonctions", |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (f, (on, mem)) in FEATURES.iter().zip(&etat.features) {
                    let mut v = *on;
                    if interrupteur(ui, &mut v, Ligne { titre: fixe(f.title), aide: &poids(*mem), ..Default::default() }) {
                        if !f.set(v) {
                            s.message = Some(mot("Windows a refusé ce changement.", "Windows refused this change.").into());
                        }
                        change = true;
                    }
                }
                ui.add_space(6.0);
                texte(ui, mot("Jamais coupés : antivirus, pare-feu et mises à jour.", "Never turned off: antivirus, firewall and updates."), corps(PETIT), discret());
            });
        });
        self.bloc(ui, Rect::from_min_size(z.min + vec2(a + GAP, h1 + GAP), vec2(w - a - GAP, h2)), |s, ui| {
            let titre = mot("Applis au démarrage", "Startup apps");
            if entete(ui, titre, bouton_infos) {
                s.ouvrir(&ctx, Modale::Infos(titre, vec![
                    (mot("Une appli coupée", "An app turned off"), mot("Elle ne s'ouvre plus avec Windows. Un clic l'ouvre toujours.", "It no longer opens with Windows. A click still opens it.")),
                    (mot("Tout couper", "Turn all off"), mot("Coupe toutes les applis, sauf les utiles : sauvegarde, appareils, connexion, mises à jour.", "Turns off every app, except useful ones: backup, devices, connection, updates.")),
                    (mot("La mémoire prise", "Memory used"), mot("Passe le curseur sur une appli pour la voir.", "Move the cursor over an app to see it.")),
                ]));
            }
            deux = defiler(ui, "démarrage", |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if etat.startup.is_empty() {
                    texte(ui, mot("Aucune appli ne s'ouvre avec Windows.", "No app opens with Windows."), corps(TEXTE), discret());
                }
                for a in &etat.startup {
                    let mut v = a.on;
                    // Pourquoi « Tout couper » la laisse : ce qu'on perdrait.
                    let note = if a.on { a.stays.why() } else { "" };
                    let aide = if a.memory == 0 && a.known() { mot("Pas ouverte en ce moment", "Not open right now").into() } else { poids(a.memory) };
                    let l = Ligne { titre: fixe(&a.label), aide: &aide, note, ..Default::default() };
                    ui.push_id(&a.label, |ui| {
                        if interrupteur(ui, &mut v, l) {
                            a.set(v);
                            change = true;
                        }
                    });
                }
            });
        });
        retenir(&ctx, "windows", un.max(deux));
        // Après un clic, les lignes gardent leur place : rien ne saute sous la souris.
        self.menage = Some(if change { tidy::read().in_order_of(&etat) } else { etat });
    }

    /// Résumé, et les deux boutons qui font tout d'un coup.
    fn windows_haut(&mut self, ui: &mut Ui, e: &tidy::State) -> bool {
        let (part, total) = {
            let l = self.moteur.live.lock().unwrap();
            (l.sample.parts_mem.other, l.sample.mem.total)
        };
        let n = e.features.iter().filter(|f| f.0).count() + e.startup.iter().filter(|a| a.cuttable()).count();
        let restent = e.startup.iter().filter(|a| a.on && !a.cuttable()).count();
        let mut change = false;
        entete(ui, mot("Alléger Windows", "Lighten Windows"), |b| {
            b.spacing_mut().item_spacing.x = 10.0;
            if bouton(b, "", mot("Tout couper", "Turn all off"), Genre::Plein, TITRE_H, n > 0).clicked() {
                let (ok, non) = tidy::lighten();
                let fait = match ok {
                    0 => String::new(),
                    1 => mot("Un élément coupé. Redémarre le PC.", "One item turned off. Restart the PC.").into(),
                    n => dire!("{n} éléments coupés. Redémarre le PC.", "{n} items turned off. Restart the PC."),
                };
                let refus = if non.is_empty() { String::new() } else { dire!("Windows a refusé : {}.", "Windows refused: {}.", non.join(", ")) };
                self.message = Some(format!("{fait} {refus}").trim().to_string());
                change = true;
            }
            if bouton(b, "", mot("Tout remettre", "Put all back"), Genre::Verre, TITRE_H, e.changed > 0).clicked() {
                let non = tidy::restore_all();
                self.message = Some(if non == 0 { mot("Windows est comme avant. Redémarre le PC.", "Windows is as it was. Restart the PC.").into() } else { dire!("{non} retours refusés : réessaie après un redémarrage.", "{non} refused: try again after a restart.") });
                change = true;
            }
        });
        let dit = match (n, restent) {
            (0, 0) => mot("Tout est coupé.", "Everything is off.").to_string(),
            (0, _) => mot("Tout est coupé, sauf les applis utiles.", "Everything is off, except useful apps.").into(),
            (1, _) => mot("Un élément à couper.", "One item to turn off.").into(),
            (n, _) => dire!("{n} éléments à couper.", "{n} items to turn off."),
        };
        let pris = if total > 0 { dire!(" Windows et le reste prennent {} sur {}.", " Windows and the rest take {} of {}.", gb((part as f64 * total as f64) as u64), gb(total)) } else { String::new() };
        texte(ui, &format!("{dit}{pris}"), corps(TEXTE), discret());
        change
    }

    // ───────────── État du PC ─────────────

    /// Regarde l'état du PC dans un fil à part. Rien n'est changé.
    /// `au_retour` : seulement si Internet est revenu.
    fn ausculter(&self, ctx: &Context, au_retour: bool) {
        /// Une seule vérification à la fois.
        fn prendre(sante: &Mutex<Sante>) -> bool {
            let mut s = sante.lock().unwrap();
            let libre = s.etape.is_none();
            if libre {
                s.etape = Some(mot("Vérification…", "Checking…").into());
            }
            libre
        }
        let (sante, ctx) = (self.sante.clone(), ctx.clone());
        if !au_retour && !prendre(&sante) {
            return;
        }
        std::thread::spawn(move || {
            if au_retour && !(health::internet() && prendre(&sante)) {
                return;
            }
            ctx.request_repaint();
            let r = health::look(false);
            let mut s = sante.lock().unwrap();
            s.vu = Some(r);
            s.etape = None;
            drop(s);
            ctx.request_repaint();
        });
    }

    /// Six vérifications, et un bouton qui règle ce qui peut l'être.
    fn etat_pc(&mut self, ui: &mut Ui) {
        const REVOIR: Duration = Duration::from_secs(5);
        let ctx = ui.ctx().clone();
        let (vu, etape) = {
            let s = self.sante.lock().unwrap();
            (s.vu.clone(), s.etape.clone())
        };
        // Un jeu est ouvert, même sans boost : ni recherche, ni installation à côté.
        let libre = self.moteur.phase() == Phase::Idle;
        if vu.is_none() && etape.is_none() && libre {
            self.ausculter(&ctx, false);
        }
        // Vérifié sans Internet : recommencé tout seul dès qu'il revient.
        if vu.as_ref().is_some_and(|v| v.offline) && etape.is_none() && libre {
            ctx.request_repaint_after(REVOIR);
            if self.essai_reseau.elapsed() > REVOIR {
                self.essai_reseau = Instant::now();
                self.ausculter(&ctx, true);
            }
        }
        let todo = vu.as_ref().map(|v| v.todo.clone()).unwrap_or_default();
        entete(ui, mot("État du PC", "PC status"), |b| {
            b.spacing_mut().item_spacing.x = 10.0;
            if let Some(e) = &etape {
                texte_court(b, e, corps(TEXTE), discret());
                b.add(Spinner::new().size(16.0).color(BLANC));
                return;
            }
            if !todo.is_empty() && bouton(b, "", mot("Tout régler", "Fix it all"), Genre::Plein, TITRE_H, libre).clicked() {
                self.ouvrir(&ctx, Modale::Reparer(todo.clone(), todo.drivers.iter().map(|_| true).chain(todo.apps.iter().map(|a| a.safe())).collect()));
            }
            if bouton(b, "", mot("Vérifier", "Check again"), Genre::Verre, TITRE_H, libre).clicked() {
                self.ausculter(&ctx, false);
            }
        });
        ui.add_space(2.0);
        const CASE: f32 = 46.0;
        let (z, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0 * CASE), Sense::hover());
        if vu.is_none() && !libre {
            ui.painter().text(z.left_top() + vec2(0.0, 10.0), Align2::LEFT_CENTER, mot("La vérification se fera après ta partie.", "The check will run after your session."), corps(TEXTE), discret());
        }
        let checks = vu.map(|v| v.checks).unwrap_or_default();
        let l = ((z.width() - 2.0 * 20.0) / 3.0).floor();
        for (i, c) in checks.iter().enumerate() {
            let r = Rect::from_min_size(z.min + vec2((i % 3) as f32 * (l + 20.0), (i / 3) as f32 * CASE), vec2(l, CASE));
            let mut droite = r.right();
            if let Some((nom, cible, args)) = &c.open {
                let mut b = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)));
                let b = bouton(&mut b, "", nom, Genre::Verre, MENU_H, true);
                if b.clicked() {
                    if cible == health::UNDO {
                        self.ouvrir(&ctx, Modale::Pilotes(drivers::Book::load().swaps.into_iter().map(|s| s.name).collect()));
                    } else {
                        win::launch(cible, args);
                    }
                }
                droite = b.rect.left() - 10.0;
            }
            let (signe, couleur) = match c.level {
                health::Level::Good => (ico::CHECK, sur_teinte(charte(&ctx).accent)),
                health::Level::Bad => (ico::TRIANGLE_ALERT, alerte()),
                health::Level::Hint => (ico::LIGHTBULB, BLANC),
                health::Level::Unknown => (ico::MINUS, discret()),
            };
            icone(ui.painter(), r.left(), r.center().y, signe, 17.0, couleur);
            let t = Rect::from_min_max(pos2(r.left() + 28.0, r.top() + 4.0), pos2(droite, r.bottom()));
            let mut t = ui.new_child(UiBuilder::new().max_rect(t).layout(Layout::top_down(Align::Min)));
            t.spacing_mut().item_spacing.y = 1.0;
            texte_court(&mut t, c.title, moyen(TEXTE), BLANC);
            // Coupé s'il est trop long : la phrase entière vient alors au survol.
            texte_court(&mut t, &c.text, corps(PETIT), discret());
        }
    }

    /// Avant de toucher au PC : ce qui va être fait, et les risques.
    fn reparer(&mut self, ui: &mut Ui, t: &health::Todo, on: &mut [bool]) -> bool {
        let ctx = ui.ctx().clone();
        let haut = ui.cursor().top();
        ui.label(RichText::new(mot("Tout régler", "Fix it all")).font(gras(MOYEN)).color(BLANC));
        ui.add_space(6.0);
        let mut l = vec![];
        match t.updates {
            0 => {}
            1 => l.push(mot("Installer la mise à jour de Windows.", "Install the Windows update.").to_string()),
            n => l.push(dire!("Installer les {n} mises à jour de Windows.", "Install the {n} Windows updates.")),
        }
        if !t.devices.is_empty() {
            l.push(dire!("Chercher chez Microsoft un pilote pour : {}.", "Ask Microsoft for a driver for: {}.", t.devices.join(", ")));
        }
        if t.temp > 0 {
            l.push(dire!("Supprimer {} de fichiers temporaires de plus d'une semaine. C'est définitif.", "Delete {} of temporary files over a week old. This is permanent.", gb(t.temp)));
        }
        let ligne = |ui: &mut Ui, x: &str| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                symbole(ui, ico::CHECK, 18.0, sur_teinte(charte(ui.ctx()).accent));
                texte(ui, x, corps(TEXTE), BLANC);
            });
        };
        l.iter().for_each(|x| ligne(ui, x));
        let (pilotes, applis) = on.split_at_mut(t.drivers.len());
        let cocher = |ui: &mut Ui, id: &str, noms: Vec<&str>, on: &mut [bool], dit: &dyn Fn(usize) -> String| {
            let n = on.iter().filter(|x| **x).count();
            deroulant(ui, id, &dit(n), vec2(ui.available_width(), MENU_H), Coche::Toutes(mot("Tout", "All")), &noms, on);
            ui.add_space(6.0);
        };
        let compte = |n: usize, total: usize, un: &str, des: &str| {
            let nom = if total > 1 { des } else { un };
            if n == total { format!("{n} {nom}") } else { dire!("{n} {nom} sur {total}", "{n} of {total} {nom}") }
        };
        if !t.drivers.is_empty() {
            ligne(ui, mot("Mettre à jour ces pilotes. L'ancien revient seul si quelque chose ne marche plus.", "Update these drivers. The old one comes back alone if something stops working."));
            cocher(ui, mot("Pilotes à mettre à jour", "Drivers to update"), t.drivers.iter().map(String::as_str).collect(), pilotes, &|n| compte(n, t.drivers.len(), mot("pilote", "driver"), mot("pilotes", "drivers")));
        }
        if !t.apps.is_empty() {
            ligne(ui, mot("Mettre à jour ces applis. Enregistre ton travail, elles peuvent se fermer. Lancer accepte leurs conditions.", "Update these apps. Save your work, they may close. Starting accepts their terms."));
            cocher(ui, mot("Applis à mettre à jour", "Apps to update"), t.apps.iter().map(|a| a.name.as_str()).collect(), applis, &|n| compte(n, t.apps.len(), mot("appli", "app"), mot("applis", "apps")));
        }
        let installe = t.updates > 0 || !t.devices.is_empty() || pilotes.contains(&true);
        if installe {
            ui.add_space(4.0);
            texte(ui, mot("Laisse le PC branché et l'appli ouverte, jusqu'à 30 minutes. Internet ou le son peuvent se couper un instant. Un point de restauration est créé d'abord, si la protection de Windows est active.", "Keep the PC plugged in and the app open, up to 30 minutes. The Internet or the sound may drop for a moment. A restore point is created first, if Windows protection is on."), corps(TEXTE), discret());
        }
        let batterie = installe && win::on_battery();
        if batterie {
            texte(ui, mot("Le PC est sur batterie : branche-le d'abord.", "The PC is on battery: plug it in first."), corps(TEXTE), alerte());
        }
        ui.add_space(8.0);
        let mut fermer = false;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::right_to_left(Align::Center), |d| {
            fermer |= bouton(d, "", mot("Annuler", "Cancel"), Genre::Verre, BOUTON_H, true).clicked();
            let mut choisi = t.clone();
            let mut garde = pilotes.iter().chain(applis.iter());
            choisi.drivers.retain(|_| garde.next() == Some(&true));
            choisi.apps.retain(|_| garde.next() == Some(&true));
            if bouton(d, "", mot("Lancer", "Start"), Genre::Plein, BOUTON_H, !batterie && !choisi.is_empty()).clicked() {
                self.lancer_reparation(&ctx, choisi);
                fermer = true;
            }
        });
        retenir(&ctx, "réparer", ui.cursor().top() - haut + 40.0);
        fermer
    }

    /// Avant de remettre les anciens pilotes.
    fn remettre_pilotes(&mut self, ui: &mut Ui, l: &[String]) -> bool {
        let ctx = ui.ctx().clone();
        let haut = ui.cursor().top();
        ui.label(RichText::new(mot("Remettre les anciens pilotes ?", "Put the previous drivers back?")).font(gras(MOYEN)).color(BLANC));
        ui.add_space(4.0);
        texte(ui, &l.join(", "), corps(TEXTE), BLANC);
        texte(ui, mot("Si un appareil marche moins bien. Internet ou le son peuvent se couper un instant.", "If a device works less well. The Internet or the sound may drop for a moment."), corps(TEXTE), discret());
        ui.add_space(8.0);
        let mut fermer = false;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::right_to_left(Align::Center), |d| {
            fermer |= bouton(d, "", mot("Annuler", "Cancel"), Genre::Verre, BOUTON_H, true).clicked();
            if bouton(d, "", mot("Remettre", "Put back"), Genre::Plein, BOUTON_H, true).clicked() {
                fermer = true;
                let (sante, ctx) = (self.sante.clone(), ctx.clone());
                sante.lock().unwrap().etape = Some(mot("Retour aux anciens pilotes…", "Going back to the previous drivers…").into());
                std::thread::spawn(move || {
                    let non = health::put_back();
                    let dit = if non.is_empty() { mot("Anciens pilotes remis. Redémarre le PC si besoin.", "Previous drivers are back. Restart the PC if needed.").into() } else { dire!("Windows a refusé de remettre : {}. Utilise le point de restauration.", "Windows refused to put back: {}. Use the restore point.", non.join(", ")) };
                    let vu = health::look(false);
                    *sante.lock().unwrap() = Sante { vu: Some(vu), etape: None, bilan: Some(dit) };
                    ctx.request_repaint();
                });
            }
        });
        retenir(&ctx, "pilotes", ui.cursor().top() - haut + 40.0);
        fermer
    }

    /// Des pilotes attendaient un redémarrage : marchent-ils ? Regardé une fois, à l'ouverture.
    fn verifier_pilotes(&self, ctx: &Context) {
        if !drivers::waiting() {
            return;
        }
        let (sante, ctx, e) = (self.sante.clone(), ctx.clone(), self.moteur.clone());
        sante.lock().unwrap().etape = Some(mot("Vérification des nouveaux pilotes…", "Checking the new drivers…").into());
        std::thread::spawn(move || {
            // Le temps que Windows finisse de démarrer, et que la partie en cours se termine.
            std::thread::sleep(Duration::from_secs(20));
            while e.phase() != Phase::Idle {
                std::thread::sleep(Duration::from_secs(5));
            }
            let bilan = drivers::after_restart();
            let mut s = sante.lock().unwrap();
            s.etape = None;
            s.bilan = bilan;
            drop(s);
            ctx.request_repaint();
        });
    }

    fn lancer_reparation(&self, ctx: &Context, t: health::Todo) {
        let (sante, ctx) = (self.sante.clone(), ctx.clone());
        sante.lock().unwrap().etape = Some(mot("Préparation…", "Getting ready…").into());
        std::thread::spawn(move || {
            let d = health::repair(&t, |e| {
                sante.lock().unwrap().etape = Some(e);
                ctx.request_repaint();
            });
            sante.lock().unwrap().etape = Some(mot("Vérification…", "Checking…").into());
            let vu = health::look(true);
            let mut s = sante.lock().unwrap();
            *s = Sante { vu: Some(vu), etape: None, bilan: Some(d.say()) };
            drop(s);
            ctx.request_repaint();
        });
    }

    // ───────────── Fenêtres par-dessus ─────────────

    fn dire_avis(&mut self, dit: &'static str) {
        self.avis = Some((Instant::now(), dit));
    }

    /// Petit avis sous les boutons de la fenêtre. Il s'efface seul au bout de 5 secondes.
    fn avis(&mut self, ctx: &Context) {
        const DUREE: f32 = 5.0;
        let Some((depuis, dit)) = self.avis else { return };
        let age = depuis.elapsed().as_secs_f32();
        if age >= DUREE {
            self.avis = None;
            return;
        }
        // Il se fond à l'arrivée et au départ, et reste fixe entre les deux.
        let k = (age / 0.14).min((DUREE - age) / 0.3).clamp(0.0, 1.0);
        ctx.request_repaint_after(Duration::from_secs_f32(if k < 1.0 { 0.0 } else { (DUREE - 0.3 - age).max(0.0) }));
        let e = ctx.screen_rect();
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("avis")));
        let g = p.layout_no_wrap(dit.into(), moyen(TEXTE), BLANC.gamma_multiply(k));
        let r = Rect::from_min_size(pos2(e.right() - 24.0 - (g.size().x + 58.0), self.commandes.bottom() + 14.0), vec2(g.size().x + 58.0, 44.0));
        p.rect_filled(r, CornerRadius::same(22), Color32::from_rgb(0x1D, 0x1E, 0x22).gamma_multiply(k));
        p.rect_stroke(r, CornerRadius::same(22), Stroke::new(1.2_f32, self.accent().gamma_multiply(0.66 * k)), StrokeKind::Inside);
        icone(&p, r.left() + 16.0, r.center().y, ico::ZAP, 17.0, sur_teinte(self.accent()).gamma_multiply(k));
        p.galley(pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, BLANC);
    }

    fn modale(&mut self, ctx: &Context, g: &Game) {
        let Some(mut m) = self.modale.take() else { return };
        let dt = ((ctx.input(|i| i.time) - self.modale_a) as f32 / 0.16).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - dt).powi(3);
        if dt < 1.0 {
            ctx.request_repaint();
        }
        let ecran = ctx.screen_rect();
        let carte_g = self.moteur.live.lock().unwrap().card.as_ref().map_or(String::new(), |c| c.name.clone());
        let mut conseils: Vec<Conseil> = vec![];
        let mut images: Option<Vec<(&'static str, String)>> = None;
        if matches!(m, Modale::Astuces) {
            let trouve = self.techniques.lock().unwrap().get(&g.id).copied();
            let derniere = self.parties.iter().rev().find(|p| p.id == g.id);
            let echelle = trouve.and_then(|f| upscale::pick(&carte_g, &f));
            conseils = conseils_pour(&g.id, &carte_g, echelle, derniere.and_then(|p| p.fps).map(|f| f.avg));
            images = trouve.map(|f| upscale::advice(g, &carte_g, &f, derniere));
        }
        let taille = match &m {
            Modale::Frein(l) => vec2(560.0, 150.0 + haut_frein(ctx, l, 508.0)),
            Modale::Astuces => vec2(600.0, 214.0 + (conseils.len() + images.as_ref().map_or(1, |v| v.len())) as f32 * LIGNE_ASTUCE),
            // Sans rien à proposer, une phrase de deux lignes prend la place de la liste.
            Modale::Ajout(l) => vec2(520.0, (190.0 + if l.is_empty() { 30.0 } else { l.len().min(7) as f32 * 46.0 }).min(ecran.height() - 60.0)),
            Modale::Memoire(l) => vec2(580.0, (176.0 + l.len() as f32 * LIGNE_POSTE).min(ecran.height() - 40.0)),
            Modale::Place(_) => vec2(560.0, hauteur(ctx, "place", 290.0)),
            Modale::Bilan(_) | Modale::Partie(_) => vec2(720.0, 560.0_f32.min(ecran.height() - 40.0)),
            Modale::Comparer => vec2(680.0, hauteur(ctx, "comparer", 486.0)),
            Modale::Infos(titre, l) => vec2(if l.len() > SUR_UNE_COLONNE { 860.0 } else { 560.0 }, hauteur(ctx, &format!("infos {titre}"), 380.0).min(ecran.height() - 40.0)),
            Modale::Pilotes(_) => vec2(520.0, hauteur(ctx, "pilotes", 200.0)),
            Modale::Reparer(..) => vec2(560.0, hauteur(ctx, "réparer", 300.0)),
        };
        let r = Rect::from_center_size(ecran.center(), taille);
        let mut fermer = !liste_ouverte(ctx) && ctx.input(|i| i.key_pressed(Key::Escape));
        let verre = charte(ctx).glace.is_some();
        Area::new(Id::new("voile")).order(Order::Foreground).fixed_pos(Pos2::ZERO).show(ctx, |ui| {
            let f = ui.allocate_rect(ecran, Sense::click());
            ui.painter().rect_filled(ecran, 0.0, Color32::from_black_alpha((if verre { 136.0 } else { 150.0 } * e) as u8));
            let mut c = ui.new_child(UiBuilder::new().max_rect(r));
            c.multiply_opacity(e);
            if f.clicked() && !f.interact_pointer_pos().is_some_and(|p| r.contains(p)) {
                fermer = true;
            }
            // La barre du haut reste utilisable : déplacer, réduire, fermer.
            self.poignee(ui, Rect::from_min_max(ecran.min, pos2(ecran.right(), self.commandes.bottom())));
            let mut b = ui.new_child(UiBuilder::new().max_rect(self.commandes).layout(Layout::right_to_left(Align::Center)));
            self.commandes(&mut b);
            fenetre(&mut c, r, |ui| match &mut m {
                Modale::Bilan(b) => fermer |= self.partie(ui, &b.play, Some(&b.message), dt),
                Modale::Frein(l) => fermer |= self.frein(ui, l, g),
                Modale::Astuces => fermer |= astuces(ui, g, &conseils, images.as_deref()),
                Modale::Ajout(l) => fermer |= self.ajout(ui, l),
                Modale::Memoire(l) => fermer |= self.memoire(ui, l),
                Modale::Place(p) => fermer |= self.place(ui, p),
                Modale::Partie(p) => fermer |= self.partie(ui, p, None, dt),
                Modale::Comparer => fermer |= self.comparer(ui, g),
                Modale::Reparer(t, on) => fermer |= self.reparer(ui, t, on),
                Modale::Infos(titre, l) => fermer |= explications(ui, titre, l),
                Modale::Pilotes(l) => fermer |= self.remettre_pilotes(ui, l),
            });
        });
        // Un bouton de la fenêtre a pu en ouvrir une autre.
        if !fermer && self.modale.is_none() {
            self.modale = Some(m);
        }
    }

    /// Depuis l'accueil : ce qui a freiné la dernière partie, et où le corriger.
    fn frein(&mut self, ui: &mut Ui, l: &Limit, g: &Game) -> bool {
        let ctx = ui.ctx().clone();
        ui.label(RichText::new(dire!("Ta dernière partie de {}", "Your last session of {}", g.name)).font(gras(MOYEN)).color(BLANC));
        ui.add_space(6.0);
        bloc_frein(ui, l);
        let mut fermer = false;
        let bas = ui.max_rect();
        let bas = Rect::from_min_max(pos2(bas.left(), bas.bottom() - 40.0), bas.max);
        let mut d = ui.new_child(UiBuilder::new().max_rect(bas).layout(Layout::right_to_left(Align::Center)));
        // Le remède d'abord : c'est lui, le bouton principal, quand il y en a un.
        let (non, genre) = if l.settled() || matches!(l.cause, Cause::Game | Cause::Heat | Cause::Watts) { (mot("Fermer", "Close"), Genre::Verre) } else { (mot("Plus tard", "Later"), Genre::Verre) };
        fermer |= bouton(&mut d, "", non, genre, BOUTON_H, true).clicked();
        match l.cause {
            _ if l.settled() => {}
            Cause::Memory if !l.browser.is_empty() && !self.cfg.profile(&g.id).force_browsers => {
                if bouton(&mut d, "", &dire!("Fermer {} d'office", "Force {} to close", l.browser), Genre::Plein, BOUTON_H, true).clicked() {
                    self.regler(|p| p.force_browsers = true);
                    self.message = Some(dire!("Au prochain boost, {} se fermera sans question. Un texte en cours d'écriture peut être perdu.", "At the next boost, {} will close without asking. Text you are typing may be lost.", l.browser));
                    fermer = true;
                }
            }
            Cause::Memory if l.app.as_ref().is_some_and(|a| self.a_fermer(g, &a.0)) => {
                let (cle, nom) = l.app.clone().unwrap_or_default();
                let nom = fixe(&nom);
                if bouton(&mut d, "", &dire!("Fermer {nom} au boost", "Close {nom} when boosting"), Genre::Plein, BOUTON_H, true).clicked() {
                    self.regler(|p| {
                        p.options.close_apps = true;
                        if !p.flipped_apps.remove(&cle) {
                            p.flipped_apps.insert(cle);
                        }
                    });
                    self.message = Some(dire!("Au prochain boost de {}, {nom} se fermera.", "At the next boost of {}, {nom} will close.", g.name));
                    fermer = true;
                }
            }
            Cause::Memory if l.lightens() => {
                if bouton(&mut d, "", mot("Alléger Windows", "Lighten Windows"), Genre::Plein, BOUTON_H, true).clicked() {
                    self.aller(&ctx, Page::Windows);
                    fermer = true;
                }
            }
            Cause::Memory | Cause::Graphics | Cause::Processor | Cause::VideoMemory | Cause::Cap => {
                if bouton(&mut d, "", mot("Réglages du jeu", "Game settings"), Genre::Plein, BOUTON_H, true).clicked() {
                    self.chercher_techniques(&ctx, g);
                    self.ouvrir(&ctx, Modale::Astuces);
                }
            }
            _ => {}
        }
        fermer
    }

    /// Cherche une fois, à part, ce que le jeu propose comme mise à l'échelle.
    fn chercher_techniques(&self, ctx: &Context, g: &Game) {
        if self.techniques.lock().unwrap().contains_key(&g.id) {
            return;
        }
        let (t, g, ctx) = (self.techniques.clone(), g.clone(), ctx.clone());
        std::thread::spawn(move || {
            let f = upscale::look(&g);
            t.lock().unwrap().insert(g.id, f);
            ctx.request_repaint();
        });
    }

    /// Une partie, à sa fin ou depuis l'historique : ses chiffres, ses courbes, et qui utilisait
    /// le PC. `fin` : ce que l'appli a remis en place.
    fn partie(&mut self, ui: &mut Ui, p: &Play, fin: Option<&str>, dt: f32) -> bool {
        ui.label(RichText::new(&p.name).font(gras(MOYEN)).color(BLANC));
        let sous = fin.map_or_else(
            || {
                let (d, duree) = (&p.date, history::duration(p.secs));
                let mode = if p.boosted { mot("avec boost", "with boost") } else { mot("sans boost", "without boost") };
                dire!("{} à {:02} h {:02}, {duree}, {mode}", "{}, {}:{:02}, {duree}, {mode}", jour(d), d.h, d.mi)
            },
            |m| dire!("Partie terminée. {m}", "Session over. {m}"),
        );
        texte(ui, &sous, corps(TEXTE), discret());
        ui.add_space(8.0);
        let trace = p.trace.as_ref().filter(|t| t.sound());
        // Un onglet vide n'apprend rien : il n'est pas là.
        let mut vues = vec![(Vue::Chiffres, mot("Chiffres", "Figures"))];
        if trace.is_some() {
            vues.push((Vue::Courbes, mot("Courbes", "Curves")));
        }
        if p.parts[0].is_some() {
            vues.push((Vue::Parts, mot("Répartition", "Breakdown")));
        }
        let actuel = vues.iter().position(|v| v.0 == self.vue).unwrap_or(0);
        if vues.len() > 1 {
            let noms: Vec<(&str, String)> = vues.iter().map(|v| ("", v.1.to_string())).collect();
            if let Some(i) = segments(ui, "vue", &noms, actuel, BOUTON_H) {
                self.vue = vues[i].0;
            }
            ui.add_space(10.0);
        }
        let tout = ui.max_rect();
        let bas = Rect::from_min_max(pos2(tout.left(), tout.bottom() - 40.0), tout.max);
        let corps_ = Rect::from_min_max(ui.cursor().min, pos2(tout.right(), bas.top() - 12.0));
        let accent = charte(ui.ctx()).accent;
        let cols = part_colors(accent);
        let mut g = ui.new_child(UiBuilder::new().max_rect(bas).layout(Layout::left_to_right(Align::Center)));
        g.spacing_mut().item_spacing.x = 14.0;
        let mut c = ui.new_child(UiBuilder::new().max_rect(corps_).layout(Layout::top_down(Align::Min)));
        match (vues[actuel].0, trace) {
            (Vue::Courbes, Some(t)) => {
                courbes_partie(&mut c, t, accent);
                legende_deroule(&mut g, accent, t.hitches.iter().any(|h| *h > 0), t.away.iter().any(|a| *a > 0));
            }
            (Vue::Parts, _) => {
                camemberts(&mut c, &p.parts, cols);
                legende(&mut g, &[(mot("Jeu", "Game"), cols[0]), (mot("Applis", "Apps"), cols[1]), (mot("Reste", "Rest"), cols[2])]);
            }
            _ => {
                // À la fin d'une partie, les chiffres montent jusqu'à leur valeur.
                let k = if fin.is_some() { ui.ctx().animate_value_with_time(Id::new(("bilan", self.modale_a as i64)), if dt > 0.0 { 1.0 } else { 0.0 }, 0.7) } else { 1.0 };
                chiffres_partie(&mut c, p, 1.0 - (1.0 - k).powi(3));
            }
        }
        let mut d = ui.new_child(UiBuilder::new().max_rect(bas).layout(Layout::right_to_left(Align::Center)));
        d.spacing_mut().item_spacing.x = 10.0;
        let fermer = bouton(&mut d, "", mot("Fermer", "Close"), Genre::Verre, BOUTON_H, true).clicked();
        if fin.is_some() && !self.fermees.is_empty() {
            let noms: Vec<&str> = self.fermees.iter().map(|c| c.label.as_str()).collect();
            if bulle(bouton(&mut d, "", mot("Rouvrir mes applis", "Reopen my apps"), Genre::Verre, BOUTON_H, true), &noms.join(", ")).clicked() {
                self.rouvrir();
            }
        }
        fermer
    }

    fn rouvrir(&mut self) {
        let l = std::mem::take(&mut self.fermees);
        std::thread::spawn(move || l.iter().for_each(Closed::reopen));
    }

    /// Avec et sans boost, mesure par mesure. Un écart qui tient du hasard est dit comme tel.
    fn comparer(&mut self, ui: &mut Ui, g: &Game) -> bool {
        /// Tout sauf les cinq lignes du tableau.
        const RESTE: f32 = 262.0;
        let ctx = ui.ctx().clone();
        let haut = ui.cursor().top();
        // Dans une fenêtre basse, les lignes se serrent pour que tout tienne.
        let ligne = ((ctx.screen_rect().height() - 40.0 - RESTE) / 5.0).clamp(34.0, 47.0);
        let Versuses { lines, plays: [sans, avec] } = history::versus(&self.parties, &g.id);
        ui.label(RichText::new(mot("Avec ou sans boost", "With or without the boost")).font(gras(MOYEN)).color(BLANC));
        texte(ui, &g.name, corps(TEXTE), discret());
        ui.add_space(6.0);
        let (t, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0 + ligne * lines.len() as f32), Sense::hover());
        let p = ui.painter();
        let col = [0.60, 0.79].map(|x| t.left() + t.width() * x);
        let accent = charte(&ctx).accent;
        for (x, nom, c) in [(col[0], mot("Avec", "With"), accent), (col[1], mot("Sans", "Without"), blanc(150))] {
            let q = p.text(pos2(x, t.top() + 12.0), Align2::RIGHT_CENTER, nom, moyen(TEXTE), BLANC);
            p.circle_filled(pos2(q.left() - 11.0, q.center().y), 4.0, c);
        }
        p.text(pos2(t.right(), t.top() + 12.0), Align2::RIGHT_CENTER, mot("Écart", "Difference"), moyen(TEXTE), BLANC);
        let noms = [
            (mot("Images par seconde", "Frames per second"), mot("en moyenne", "on average")),
            (mot("Pires moments", "Worst moments"), mot("1 % des images les plus lentes", "slowest 1% of frames")),
            (mot("Saccades", "Stutters"), mot("par minute", "per minute")),
            (mot("Mémoire utilisée", "Memory used"), mot("en moyenne", "on average")),
            (mot("Carte graphique", "Graphics card"), mot("au plus chaud", "at the hottest")),
        ];
        for (i, (l, (nom, note))) in lines.iter().zip(noms).enumerate() {
            let y = t.top() + 30.0 + ligne * i as f32;
            p.hline(t.x_range(), y, Stroke::new(1.0_f32, blanc(22)));
            // Les saccades ne sont comptées que depuis la 2.8.
            let note = if i == 2 && l.values == [None, None] { mot("comptées dès ta prochaine partie", "counted from your next session") } else { note };
            // Quand les lignes se serrent, le détail passe à côté du nom.
            let serre = ligne < 42.0;
            let q = p.text(pos2(t.left(), y + ligne * if serre { 0.5 } else { 0.32 }), Align2::LEFT_CENTER, nom, moyen(TEXTE), BLANC);
            let ou = if serre { pos2(q.right() + 8.0, y + ligne * 0.5) } else { pos2(t.left(), y + ligne * 0.70) };
            p.text(ou, Align2::LEFT_CENTER, note, corps(PETIT), discret());
            let m = y + ligne / 2.0;
            let ecrit = |v: f32| chiffre(i, v);
            for (x, v) in [(col[0], l.values[1]), (col[1], l.values[0])] {
                p.text(pos2(x, m), Align2::RIGHT_CENTER, v.map_or("–".into(), ecrit), fort(SECTION), if v.is_some() { BLANC } else { discret() });
            }
            let ecart = ecart(i, l.values);
            let (gros, petit, c) = match l.gap {
                Gap::Missing => ("–".into(), "", discret()),
                Gap::Even => (mot("Pas d'écart net", "No clear gap").into(), "", discret()),
                Gap::Unsure => (ecart, mot("à confirmer", "to confirm"), discret()),
                Gap::Better => (ecart, mot("mieux", "better"), BLANC),
                Gap::Worse => (ecart, mot("moins bien", "worse"), alerte()),
            };
            let dy = if petit.is_empty() || serre { 0.0 } else { 9.0 };
            let q = p.text(pos2(t.right(), m + dy), Align2::RIGHT_CENTER, petit, corps(PETIT), discret());
            let droite = if serre && !petit.is_empty() { q.left() - 7.0 } else { t.right() };
            p.text(pos2(droite, m - dy), Align2::RIGHT_CENTER, gros, if petit.is_empty() { corps(TEXTE) } else { fort(TEXTE) }, c);
        }
        ui.add_space(4.0);
        // Sur quoi repose le comparatif, et ce qui le rendrait plus sûr.
        let manque = (sans.min(avec) < 2).then_some(avec < sans);
        let mut phrase = if sans + avec == 0 {
            mot("Aucune partie de plus de 8 min pour l'instant.", "No session over 8 min so far.").to_string()
        } else {
            dire!("Parties de plus de 8 min : {avec} avec boost, {sans} sans.", "Sessions over 8 min: {avec} with boost, {sans} without.")
        };
        if let Some(boost) = manque {
            phrase += if boost {
                mot(" Rejoue 10 min avec boost, au même endroit.", " Play 10 more min with boost, in the same place.")
            } else {
                mot(" Rejoue 10 min sans boost, au même endroit.", " Play 10 more min without boost, in the same place.")
            };
        } else if lines.iter().any(|l| l.gap == Gap::Unsure) {
            phrase += mot(" Il en faut quelques-unes de plus.", " A few more are needed.");
        }
        ui.add(Label::new(RichText::new(phrase).font(corps(TEXTE)).color(blanc(225))).wrap());
        ui.add_space(8.0);
        let mut fermer = false;
        let bas = ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::right_to_left(Align::Center), |ui| {
            fermer = bouton(ui, "", mot("Fermer", "Close"), Genre::Verre, BOUTON_H, true).clicked();
        });
        retenir(&ctx, "comparer", bas.response.rect.bottom() - haut + 48.0);
        fermer
    }

    /// Du plus gros au plus petit, puis tout le reste : la somme fait la mémoire utilisée.
    fn memoire(&mut self, ui: &mut Ui, l: &[Poste]) -> bool {
        let (pris, total) = {
            let m = &self.moteur.live.lock().unwrap().sample.mem;
            (m.total - m.free, m.total)
        };
        ui.label(RichText::new(mot("RAM", "RAM")).font(gras(MOYEN)).color(BLANC));
        texte(ui, &dire!("{} sur {}", "{} of {}", gb(pris), gb(total)), corps(TEXTE), discret());
        ui.add_space(6.0);
        let accent = charte(ui.ctx()).accent;
        let haut = ui.available_height() - 52.0;
        ScrollArea::vertical().max_height(haut).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for p in l {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), LIGNE_POSTE), Sense::hover());
                let q = ui.painter();
                let t = q.text(pos2(r.left(), r.top() + 15.0), Align2::LEFT_CENTER, fixe(&p.nom), moyen(TEXTE), BLANC);
                q.text(pos2(t.right() + 10.0, r.top() + 15.0), Align2::LEFT_CENTER, fixe(p.detail), corps(PETIT), discret());
                q.text(pos2(r.right(), r.top() + 15.0), Align2::RIGHT_CENTER, gb(p.taille), fort(TEXTE), BLANC);
                let piste = Rect::from_min_size(pos2(r.left(), r.top() + 29.0), vec2(r.width(), 5.0));
                pilule(q, piste, blanc(24));
                q.rect_filled(Rect::from_min_size(piste.min, vec2((piste.width() * p.taille as f32 / total.max(1) as f32).max(5.0).min(piste.width()), 5.0)), CornerRadius::same(3), accent);
            }
        });
        let bas = ui.max_rect();
        let bas = Rect::from_min_max(pos2(bas.left(), bas.bottom() - 40.0), bas.max);
        let mut d = ui.new_child(UiBuilder::new().max_rect(bas).layout(Layout::right_to_left(Align::Center)));
        bouton(&mut d, "", mot("Fermer", "Close"), Genre::Verre, BOUTON_H, true).clicked()
    }

    /// Le jeu ne tiendra pas en mémoire : ce qu'on peut fermer en plus, et on lance.
    fn place(&mut self, ui: &mut Ui, p: &mut Place) -> bool {
        let ctx = ui.ctx().clone();
        let haut = ui.cursor().top();
        ui.label(RichText::new(mot("La mémoire va manquer", "Memory will run short")).font(gras(MOYEN)).color(BLANC));
        let (nom, besoin, reste) = (&p.jeu.name, gb(p.besoin), gb(p.reste));
        let s = dire!(
            "Il faut environ {besoin} pour {nom}, il en restera {reste}. Ferme aussi :",
            "{nom} needs about {besoin}, {reste} will be free. Also close:"
        );
        texte(ui, &s, corps(TEXTE), blanc(225));
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
            for (_, nom, taille, on) in &mut p.liste {
                if etiquette(ui, nom, &gb(*taille), *on) {
                    *on = !*on;
                }
            }
        });
        ui.add_space(8.0);
        let gain: u64 = p.liste.iter().filter(|x| x.3).map(|x| x.2).sum();
        let s = if gain > 0 {
            dire!("{} de plus pour le jeu, les prochaines fois aussi. Enregistre ton travail.", "{} more for the game, next times too. Save your work.", gb(gain))
        } else {
            mot("Rien de coché : tout reste ouvert.", "Nothing selected: everything stays open.").into()
        };
        texte(ui, &s, corps(PETIT), discret());
        ui.add_space(14.0);
        let (z, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        retenir(&ctx, "place", ui.cursor().top() - ui.spacing().item_spacing.y - haut + 48.0);
        let mut d = ui.new_child(UiBuilder::new().max_rect(z).layout(Layout::right_to_left(Align::Center)));
        d.spacing_mut().item_spacing.x = 10.0;
        let oui = bouton(&mut d, "", mot("Fermer et booster", "Close and boost"), Genre::Plein, BOUTON_H, gain > 0).clicked();
        let non = bouton(&mut d, "", mot("Booster quand même", "Boost anyway"), Genre::Verre, BOUTON_H, true).clicked();
        if !oui && !non {
            return false;
        }
        for (f, nom, _, on) in &p.liste {
            match f {
                // Ce qui est gardé ne sera plus proposé avant la prochaine ouverture de l'appli.
                _ if non || !on => {
                    self.gardees.insert(nom.clone());
                }
                Fermer::Connue(cle) => self.inverser_appli(cle),
                Fermer::Nouveau(exe, nom) => self.cfg.custom_apps.push(CustomApp { label: nom.clone(), exe: exe.clone() }),
            }
        }
        self.sauver();
        self.demarrer(&p.jeu, p.run);
        true
    }

    fn ajout(&mut self, ui: &mut Ui, l: &[(String, String)]) -> bool {
        ui.label(RichText::new(mot("Ajouter une appli à fermer", "Add an app to close")).font(gras(MOYEN)).color(BLANC));
        texte(ui, mot("Elle se fermera au boost : enregistre ton travail.", "It will close with the boost: save your work."), corps(PETIT), discret());
        ui.add_space(6.0);
        let mut fini = false;
        if l.is_empty() {
            texte(ui, mot("Ouvre l'appli voulue, puis reviens ici.", "Open the app you want, then come back here."), moyen(TEXTE), BLANC);
        }
        let deja = !self.cfg.custom_apps.is_empty();
        ScrollArea::vertical().max_height(ui.available_height() - if deja { 100.0 } else { 52.0 }).auto_shrink([false, true]).show(ui, |ui| {
            for (exe, nom) in l {
                if choix_ligne(ui, nom, exe) {
                    sound::play(sound::Sound::Toggle);
                    self.cfg.custom_apps.push(CustomApp { label: nom.clone(), exe: exe.clone() });
                    self.sauver();
                    fini = true;
                }
            }
        });
        if deja {
            let mut retire = None;
            ui.add_space(6.0);
            ScrollArea::horizontal().id_salt("ajoutées").auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    texte(ui, mot("Déjà ajoutées", "Already added"), corps(TEXTE), discret());
                    for c in &self.cfg.custom_apps {
                        if bulle(bouton(ui, ico::TRASH_2, &c.label, Genre::Verre, BOUTON_H, true), mot("Ne plus la fermer", "Stop closing it")).clicked() {
                            retire = Some(c.exe.clone());
                        }
                    }
                });
            });
            if let Some(e) = retire {
                self.cfg.custom_apps.retain(|c| c.exe != e);
                self.sauver();
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Max), |ui| {
            fini |= bouton(ui, "", mot("Fermer", "Close"), Genre::Verre, BOUTON_H, true).clicked();
        });
        fini
    }

}

/// Remet tout en état s'il le faut, puis ferme l'appli. Dans un fil à part : ça marche même
/// si la fenêtre est cachée ou l'affichage bloqué.
fn quitter(e: &Engine) {
    let e = e.clone();
    if e.phase() != Phase::Idle {
        e.request_stop();
    }
    std::thread::spawn(move || {
        while e.phase() != Phase::Idle || health::busy() {
            std::thread::sleep(Duration::from_millis(100));
        }
        win::quit()
    });
}

/// Cherche une nouvelle version peu après l'ouverture, puis deux fois par jour. Jamais
/// pendant un boost : ni réseau, ni disque.
fn surveiller_versions(e: &Engine, recente: &Mutex<Option<(PathBuf, String)>>, ctx: &Context) {
    std::thread::sleep(Duration::from_secs(8));
    let mut dite = String::new();
    loop {
        if e.phase() != Phase::Idle {
            std::thread::sleep(Duration::from_secs(60));
            continue;
        }
        if let Etat::Prete(p, v) = update::chercher() {
            if win::hidden(TITRE) && dite != v {
                tray::say(TITRE, &dire!("La version {v} est prête. Ouvre l'appli pour l'installer.", "Version {v} is ready. Open the app to install it."));
            }
            dite = v.clone();
            *recente.lock().unwrap() = Some((p, v));
            ctx.request_repaint();
        }
        std::thread::sleep(Duration::from_secs(12 * 3600));
    }
}

/// Icône près de l'horloge : son menu suit ce que fait l'appli.
fn pres_de_l_horloge(e: &Engine, ctx: &Context) {
    use tray::Order;
    let (a, b, ctx) = (e.clone(), e.clone(), ctx.clone());
    let lignes = move || {
        let trait_ = (Order::Open, String::new());
        let mut v = vec![(Order::Open, mot("Ouvrir Plein Régime", "Open Plein Régime").to_string()), trait_.clone()];
        match a.shown_phase() {
            Phase::Idle => {
                if let Some(g) = a.chosen() {
                    // Dans un menu, « & » soulignerait la lettre suivante.
                    let nom = g.name.replace('&', "&&");
                    v.push((Order::Boost, dire!("Booster {nom}", "Boost {nom}")));
                    v.push(trait_);
                }
            }
            Phase::Waiting | Phase::Playing => v.extend([(Order::Stop, mot("Arrêter le boost", "Stop the boost").to_string()), trait_]),
            _ => {}
        }
        v.push((Order::Quit, mot("Quitter", "Quit").into()));
        v
    };
    let agir = move |o: Order| match o {
        Order::Open => {
            win::show(TITRE);
            ctx.request_repaint();
        }
        Order::Boost => {
            if let Some(g) = b.chosen() {
                b.start(g, Run::Boost);
            }
        }
        Order::Stop => b.request_stop(),
        Order::Quit => quitter(&b),
    };
    tray::install(lignes, agir);
}

/// Tient à jour le texte de l'icône et, si la fenêtre est cachée, annonce la fin d'une partie.
/// `dit` : la dernière l'a déjà été.
fn annoncer(e: &Engine, dit: &std::cell::Cell<bool>) {
    let s = e.status.lock().unwrap();
    let jeu = &s.game;
    tray::tip(&match s.phase {
        Phase::Idle => TITRE.to_string(),
        Phase::Waiting | Phase::Playing if s.quiet => dire!("{jeu}, sans boost", "{jeu}, no boost"),
        _ => dire!("Boost actif : {jeu}", "Boost on: {jeu}"),
    });
    if s.phase != Phase::Idle {
        dit.set(false);
    } else if !dit.replace(true) && win::hidden(TITRE) {
        if let Some(b) = &s.ending {
            let p = &b.play;
            let fps = p.fps.filter(|_| b.played).map_or(String::new(), |f| dire!(", {:.0} images/s", ", {:.0} fps", f.avg));
            let texte = if b.played { format!("{}{fps}. {}", history::duration(p.secs), b.message) } else { b.message.clone() };
            tray::say(&p.name, &texte);
        }
    }
}

fn couleur(a: Accent) -> Color32 {
    match a {
        Accent::Red => Color32::from_rgb(0xFF, 0x5C, 0x5C),
        Accent::Orange => Color32::from_rgb(0xFF, 0x9A, 0x4D),
        Accent::Green => Color32::from_rgb(0x4F, 0xD1, 0x9A),
        Accent::Blue => Color32::from_rgb(0x5F, 0xAE, 0xFF),
        Accent::Violet => Color32::from_rgb(0xB0, 0x95, 0xFF),
        Accent::Game => BLANC,
    }
}

/// Petit camembert : l'emblème de l'appli.
fn logo(ui: &mut Ui, accent: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
    let p = ui.painter();
    let arc = |a: f32, b: f32, c: Color32| {
        let pts = (0..=24).map(|i| r.center() + Vec2::angled((a + (b - a) * i as f32 / 24.0) * std::f32::consts::TAU - 1.571) * 10.0);
        p.add(Shape::line(pts.collect(), Stroke::new(6.0_f32, c)));
    };
    arc(0.03, 0.62, accent);
    arc(0.67, 0.97, blanc(200));
}

// ───────────── Ce qui a freiné ─────────────

/// Titre, cause et remède, mis en page pour une largeur donnée.
fn textes_frein(ctx: &Context, l: &Limit, w: f32) -> [Arc<Galley>; 2] {
    let dedans = w - 2.0 * 16.0;
    ctx.fonts(|f| {
        [
            f.layout(l.why.clone(), corps(TEXTE), blanc(225), dedans),
            f.layout(l.todo.clone(), fort(TEXTE), BLANC, dedans),
        ]
    })
}

fn haut_frein(ctx: &Context, l: &Limit, w: f32) -> f32 {
    let [a, b] = textes_frein(ctx, l, w);
    a.size().y + b.size().y + 6.0 + 2.0 * 14.0
}

/// Les mesures d'une partie, en grand, puis ce qui l'a freinée. `k` : où en est leur montée.
fn chiffres_partie(ui: &mut Ui, p: &Play, k: f32) {
    let virgule = |v: f32| if langue::anglais() { format!("{v:.1}") } else { format!("{v:.1}").replace('.', ",") };
    let mut c: Vec<(String, &str)> = vec![(history::duration((p.secs as f32 * k) as u64), mot("de jeu", "played"))];
    if let Some(f) = p.fps {
        c.push((format!("{:.0}", f.avg * k), mot("images/s en moyenne", "fps on average")));
        c.push((format!("{:.0}", f.low * k), mot("images/s au pire", "fps at worst")));
        if let Some(m) = f.per_minute() {
            c.push((virgule(m * k), mot("saccades par minute", "stutters per minute")));
        }
    }
    if let Some(m) = p.trace.as_ref().and_then(|t| t.memory.iter().max()).filter(|m| **m > 0) {
        c.push((format!("{:.0} %", *m as f32 * k), mot("de mémoire au pire", "of memory at worst")));
    }
    if let Some(h) = p.heat {
        c.push((format!("{:.0} °C", h * k), mot("au plus chaud", "at the hottest")));
    }
    if p.freed > 50 << 20 {
        c.push((gb((p.freed as f64 * k as f64) as u64), mot("de mémoire libérés", "of memory freed")));
    }
    const LIGNE: f32 = 70.0;
    // Quatre par ligne. À cinq ou six, deux lignes de trois sont plus régulières.
    let n = if matches!(c.len(), 5 | 6) { 3 } else { 4 };
    let (z, _) = ui.allocate_exact_size(vec2(ui.available_width(), LIGNE * c.len().div_ceil(n) as f32), Sense::hover());
    for (i, (v, s)) in c.iter().enumerate() {
        let o = z.min + vec2(z.width() / n as f32 * (i % n) as f32, LIGNE * (i / n) as f32);
        ui.painter().text(o + vec2(0.0, 18.0), Align2::LEFT_CENTER, v, gras(GROS), BLANC);
        ui.painter().text(o + vec2(0.0, 46.0), Align2::LEFT_CENTER, *s, corps(PETIT), discret());
    }
    if let Some(l) = &p.limit {
        ui.add_space(6.0);
        bloc_frein(ui, l);
    }
}

/// Ce qui s'est passé pendant une partie, au fil du temps.
fn courbes_partie(ui: &mut Ui, t: &Trace, accent: Color32) {
    let creux = t.dip();
    let phrase = match creux {
        Some(i) => {
            let quand = history::duration(((i as f32 + 0.5) * t.step as f32) as u64);
            dire!("Plus gros creux : {} images/s à {quand}, mémoire à {} %.", "Biggest drop: {} fps at {quand}, memory at {} %.", t.low[i], t.memory[i])
        }
        None if t.fps.iter().all(|f| *f == 0) => mot("Ce jeu n'a pas donné de mesure d'images.", "This game gave no frame reading.").into(),
        None => mot("Aucun gros creux pendant cette partie.", "No big drop during this session.").into(),
    };
    let r = ui.max_rect();
    // Sous la courbe : le moment pointé par la souris, sinon le pire de la partie.
    let lu = deroule(ui, Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 30.0)), t, creux, accent, history::duration);
    ui.painter().text(pos2(r.left(), r.bottom() - 8.0), Align2::LEFT_CENTER, lu.unwrap_or(phrase), moyen(TEXTE), BLANC);
}

/// Qui utilisait la mémoire, le processeur et la carte graphique, en moyenne sur la partie.
fn camemberts(ui: &mut Ui, parts: &[Option<Parts>; 3], cols: [Color32; 4]) {
    let z = ui.max_rect();
    let l = z.width() / 3.0;
    let taille = (z.height() - 70.0).min(l - 30.0).min(190.0);
    let haut = ((z.height() - taille - 34.0) / 2.0).max(0.0);
    for (i, nom) in [mot("Mémoire", "Memory"), mot("Processeur", "Processor"), mot("Carte graphique", "Graphics card")].iter().enumerate() {
        let r = Rect::from_min_size(z.min + vec2(l * i as f32, haut), vec2(l, z.height() - haut));
        let mut c = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Center)));
        c.spacing_mut().item_spacing.y = 10.0;
        let q = parts[i].unwrap_or_default();
        let s = [
            Slice { name: mot("Jeu", "Game"), value: q.game, color: cols[0] },
            Slice { name: mot("Applis", "Apps"), value: q.apps, color: cols[1] },
            Slice { name: mot("Windows et le reste", "Windows and the rest"), value: q.other, color: cols[2] },
        ];
        let n = parts[i].map_or("–".into(), |q| format!("{:.0} %", q.game * 100.0));
        donut(&mut c, nom, taille, &s, &n, mot("pour le jeu", "for the game"));
        c.label(RichText::new(*nom).font(moyen(TEXTE)).color(BLANC));
    }
}

fn bloc_frein(ui: &mut Ui, l: &Limit) {
    let w = ui.available_width();
    let [a, b] = textes_frein(ui.ctx(), l, w);
    let (r, _) = ui.allocate_exact_size(vec2(w, a.size().y + b.size().y + 6.0 + 28.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(13), blanc(18));
    let x = r.left() + 16.0;
    let y = r.top() + 14.0;
    let ha = a.size().y;
    p.galley(pos2(x, y), a, BLANC);
    p.galley(pos2(x, y + ha + 6.0), b, BLANC);
}

// ───────────── Réglages conseillés ─────────────

type Conseil = (&'static str, &'static str);
const LIGNE_ASTUCE: f32 = 36.0;

/// Au-delà, les explications se lisent sur deux colonnes.
const SUR_UNE_COLONNE: usize = 6;

/// Le même bouton dans chaque encadré qui a des choses à expliquer.
fn bouton_infos(ui: &mut Ui) -> bool {
    bouton(ui, "", mot("Infos", "Info"), Genre::Verre, TITRE_H, true).clicked()
}

/// Ce que fait chaque élément d'un encadré : son nom, puis une phrase.
fn explications(ui: &mut Ui, titre: &str, liste: &[(&str, &str)]) -> bool {
    let haut = ui.cursor().top();
    ui.label(RichText::new(titre).font(gras(MOYEN)).color(BLANC));
    let par_colonne = if liste.len() > SUR_UNE_COLONNE { liste.len().div_ceil(2) } else { liste.len().max(1) };
    // Fenêtre basse : la liste défile, « Fermer » reste à l'écran.
    let place = ui.ctx().screen_rect().height() - 176.0;
    eframe::egui::ScrollArea::vertical().id_salt("infos").max_height(place).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 28.0;
        ui.columns(liste.len().div_ceil(par_colonne).max(1), |cols| {
            for (ui, l) in cols.iter_mut().zip(liste.chunks(par_colonne)) {
                // Une colonne d'egui étire les mots jusqu'au bord : ici, les lignes restent naturelles.
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (nom, dit) in l {
                        ui.add_space(8.0);
                        texte(ui, nom, moyen(TEXTE), BLANC);
                        texte(ui, dit, corps(TEXTE), discret());
                    }
                });
            }
        });
    });
    ui.add_space(16.0);
    let fermer = ui.allocate_ui_with_layout(vec2(ui.available_width(), 36.0), Layout::right_to_left(Align::Center), |d| bouton(d, "", mot("Fermer", "Close"), Genre::Verre, BOUTON_H, true).clicked()).inner;
    retenir(ui.ctx(), &format!("infos {titre}"), ui.cursor().top() - haut + 40.0);
    fermer
}

/// Un réglage par ligne : son nom à gauche, la valeur à choisir à droite.
fn astuces(ui: &mut Ui, g: &Game, liste: &[Conseil], images: Option<&[(&'static str, String)]>) -> bool {
    let table = |ui: &mut Ui, i: usize, nom: &str, valeur: &str| {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), LIGNE_ASTUCE), Sense::hover());
        if i > 0 {
            ui.painter().hline(r.x_range(), r.top().round() + 0.5, Stroke::new(1.0_f32, blanc(28)));
        }
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, nom, corps(TEXTE), discret());
        ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, valeur, moyen(TEXTE), BLANC);
    };
    ui.label(RichText::new(dire!("Dans les options de {}", "In the options of {}", g.name)).font(gras(MOYEN)).color(BLANC));
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    for (i, (nom, valeur)) in liste.iter().enumerate() {
        table(ui, i, nom, valeur);
    }
    ui.add_space(16.0);
    ui.label(RichText::new(mot("Pour avoir plus d'images", "To get more frames")).font(fort(SECTION)).color(BLANC));
    ui.add_space(4.0);
    match images {
        Some(v) => v.iter().enumerate().for_each(|(i, (nom, valeur))| table(ui, i, nom, valeur)),
        None => {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(Spinner::new().size(16.0).color(BLANC));
                texte(ui, mot("Recherche dans le dossier du jeu…", "Looking in the game folder…"), corps(TEXTE), discret());
            });
        }
    }
    let bas = ui.max_rect();
    let bas = Rect::from_min_max(pos2(bas.left(), bas.bottom() - 40.0), bas.max);
    let mut d = ui.new_child(UiBuilder::new().max_rect(bas).layout(Layout::right_to_left(Align::Center)));
    bouton(&mut d, "", mot("Fermer", "Close"), Genre::Verre, BOUTON_H, true).clicked()
}

/// `echelle` : technique trouvée dans le jeu. `images` : moyenne de la dernière partie.
fn conseils_pour(id: &str, carte: &str, echelle: Option<&'static str>, images: Option<f32>) -> Vec<Conseil> {
    let rtx = carte.contains("RTX");
    match id {
        "wuwa" => vec![
            (echelle.unwrap_or(if rtx { "DLSS" } else { mot("Super résolution", "Super resolution") }), "Performance"),
            (mot("Brouillard et éclairage volumétriques", "Volumetric fog and lighting"), mot("Désactivés", "Off")),
            (mot("Qualité des ombres et des effets spéciaux", "Shadow and effects quality"), mot("Faible", "Low")),
            // Une limite que le PC tient vaut mieux qu'une limite haute qui varie.
            (
                mot("Images par seconde", "Frames per second"),
                match images {
                    Some(f) if f < 42.0 => mot("45 : c'est plus stable que 60", "45: steadier than 60"),
                    Some(f) if f < 75.0 => "60",
                    Some(_) => mot("120 si le jeu le propose", "120 if the game offers it"),
                    None if rtx => mot("60, puis 120 si ça tient", "60, then 120 if it holds"),
                    None => mot("45 si 60 ne tient pas", "45 if 60 does not hold"),
                },
            ),
        ],
        "valorant" => vec![
            (mot("Rendu multithread", "Multithreaded rendering"), mot("Activé", "On")),
            (mot("Matériaux, textures et détails", "Materials, textures and details"), mot("Faible", "Low")),
            (mot("Synchronisation verticale", "Vertical sync"), mot("Désactivée", "Off")),
            (mot("NVIDIA Reflex, si tu as une carte NVIDIA", "NVIDIA Reflex, if you have an NVIDIA card"), mot("Activé + boost", "On + boost")),
        ],
        "roblox" => vec![(mot("Mode graphique", "Graphics mode"), mot("Manuel, niveau 1 à 3", "Manual, level 1 to 3")), (mot("Fréquence d'images maximale", "Maximum frame rate"), mot("Celle de ton écran, pas plus", "Same as your screen, no more"))],
        "tlauncher" => vec![
            (mot("Mod Sodium, de loin le plus gros gain", "Sodium mod, by far the biggest gain"), mot("À installer", "Install it")),
            (mot("Distance de rendu", "Render distance"), "8"),
            (mot("Distance de simulation", "Simulation distance"), "5"),
            (mot("Mémoire allouée", "Allocated memory"), mot("3 à 4 Go, au plus la moitié de la tienne", "3 to 4 GB, at most half of yours")),
        ],
        _ => vec![
            (echelle.unwrap_or(mot("Mise à l'échelle, si le jeu la propose", "Upscaling, if the game offers it")), "Performance"),
            (mot("Ombres, brouillard et reflets", "Shadows, fog and reflections"), mot("Au minimum", "Lowest")),
            (mot("Synchronisation verticale", "Vertical sync"), mot("Désactivée", "Off")),
            (mot("Limite d'images par seconde", "Frame rate limit"), mot("Celle que ton PC tient sans varier", "What your PC holds steadily")),
        ],
    }
}

/// Hauteur demandée par un contenu à l'image précédente : sa carte la suit, et c'est la
/// page qui défile. `mini` tant qu'on ne l'a pas encore mesurée.
/// « 2.5 », ou « 2.5.1 » pour une version de correction.
fn version() -> &'static str {
    let v = env!("CARGO_PKG_VERSION");
    v.strip_suffix(".0").unwrap_or(v)
}

// ───────────── Raccourci du Bureau ─────────────

/// Au premier lancement, crée le raccourci. Ensuite, le garde sur la dernière version ;
/// s'il a été supprimé à la main, il ne revient pas.
fn ranger_raccourci(cfg: &mut Config) {
    let la = win::desktop_link().is_some_and(|l| l.is_file());
    match cfg.shortcut {
        None => cfg.shortcut = Some(la || basculer_raccourci(true)),
        Some(true) if !la => cfg.shortcut = Some(false),
        Some(true) => {}
        Some(false) => return,
    }
    if la {
        std::thread::spawn(win::refresh_link);
    }
    cfg.save();
}

fn basculer_raccourci(on: bool) -> bool {
    let Some(l) = win::desktop_link() else { return false };
    if on {
        let r = std::env::current_exe().map_err(|e| e.to_string()).and_then(|e| win::make_link(&l, &e));
        if let Err(e) = &r {
            config::log(&format!("raccourci du Bureau : {e}"));
        }
        r.is_ok()
    } else {
        !l.exists() || std::fs::remove_file(&l).is_ok()
    }
}

// ───────────── Ce qu'il y a derrière la vitre ─────────────

/// Où lire à travers une vitre : le long de ses bords, là où elle est entière et où rien
/// n'est écrit. Chaque trait : x, y, largeur, hauteur, en points de dessin.
fn bords(v: &Vitre) -> Vec<Rect> {
    let (c, vu) = (v.cadre, v.vue);
    let mut t = vec![];
    let (a, b) = (vu.top().max(c.top() + 20.0), vu.bottom().min(c.bottom() - 20.0));
    if b - a > 12.0 {
        t.extend([c.left() + 6.0, c.right() - 3.0].map(|x| Rect::from_min_max(pos2(x, a), pos2(x, b))));
    }
    let (g, d) = (c.left() + 28.0, c.right() - 28.0);
    let haut = (vu.top() <= c.top()).then_some(c.top() + 3.0);
    let bas = (vu.bottom() >= c.bottom()).then_some(c.bottom() - 4.0);
    if d - g > 12.0 && vu.is_positive() {
        t.extend([haut, bas].into_iter().flatten().map(|y| Rect::from_min_max(pos2(g, y), pos2(d, y))));
    }
    t
}

/// Regarde de temps en temps ce qu'il y a derrière les vitres : leur clarté, pour que la
/// fumée suive. La lecture de l'écran attend Windows : elle a son propre fil, la fenêtre
/// reste fluide.
fn regarder(etat: &Mutex<Regard>, ctx: &Context) {
    /// La valeur sous laquelle se trouve cette part des autres.
    fn rang(v: &mut [f32], k: f32) -> f32 {
        let i = (v.len().max(1) - 1) as f32 * k;
        if v.is_empty() { 0.0 } else { *v.select_nth_unstable_by(i as usize, f32::total_cmp).1 }
    }
    let mut place = [0; 4];
    let mut calme = 0;
    let mut attente = 1500;
    loop {
        std::thread::sleep(Duration::from_millis(attente));
        attente = 1500;
        let (vitres, k, page, v) = {
            let g = etat.lock().unwrap();
            let depuis = |t: Option<Instant>| t.map_or(Duration::MAX, |t| t.elapsed());
            if g.vitres.is_empty() || depuis(g.dessine) > Duration::from_secs(3) {
                continue;
            }
            // Juste après un fondu ou un nouveau verre, l'écran n'est pas encore à jour.
            let reste = Duration::from_millis(300).saturating_sub(depuis(g.agite));
            if !reste.is_zero() {
                drop(g);
                std::thread::sleep(reste);
                attente = 1;
                continue;
            }
            (g.vitres.clone(), g.echelle, g.page, g.verre)
        };
        let Some(ici) = win::window_on_screen(TITRE) else { continue };
        calme = if ici == place { calme + 1 } else { 0 };
        place = ici;
        attente = if calme < 8 { 500 } else { 1200 };
        let [x, y, ..] = ici;
        let traits: Vec<(usize, Rect)> = vitres.iter().enumerate().flat_map(|(i, v)| bords(v).into_iter().map(move |r| (i, r))).collect();
        let pixels = |r: &Rect| [x + (r.left() * k) as i32, y + (r.top() * k) as i32, ((r.width() * k) as i32).max(1), ((r.height() * k) as i32).max(1)];
        let lu = win::screen_light(&traits.iter().map(|t| pixels(&t.1)).collect::<Vec<_>>());
        if lu.len() < traits.len() || win::window_on_screen(TITRE) != Some(ici) {
            continue;
        }
        let mut clartes = vec![vec![]; vitres.len()];
        for ((i, r), lu) in traits.iter().zip(&lu) {
            let v = &vitres[*i];
            // On défait la fumée, le voile et la lumière : il reste ce qu'il y a derrière.
            let haut = r.top() - v.cadre.top();
            let pas = if r.height() > 0.0 { 1.0 / k } else { 0.0 };
            clartes[*i].extend(lu.iter().enumerate().map(|(n, m)| derriere(*m as f32, v.fumee, haut + n as f32 * pas, v.cadre.height())));
        }
        let mut b = clartes.concat();
        if b.len() < 100 {
            continue;
        }
        let clarte = rang(&mut b, 0.92);
        let mut g = etat.lock().unwrap();
        // Le verre a pu changer pendant la lecture : elle ne vaut alors plus rien.
        if g.verre != v {
            continue;
        }
        let mut change = false;
        let ecart = |a: Option<f32>, b: f32| a.is_none_or(|a| (a - b).abs() > 6.0);
        if ecart(g.clarte, clarte) {
            g.clarte = Some(clarte);
            change = true;
        }
        if g.clartes.0 != page || g.clartes.1.len() != vitres.len() {
            g.clartes = (page, vec![None; vitres.len()]);
        }
        for (garde, c) in g.clartes.1.iter_mut().zip(&mut clartes) {
            if c.len() > 20 {
                let c = rang(c, 0.92);
                if ecart(*garde, c) {
                    *garde = Some(c);
                    change = true;
                }
            }
        }
        drop(g);
        if change {
            ctx.request_repaint();
        }
    }
}

/// Bureau de test dessiné sous la vitre, pour les captures : ici, pas de vrai Windows.
#[cfg(feature = "demo")]
fn faux_bureau(ctx: &Context) {
    let Ok(f) = std::env::var("PR_FOND") else { return };
    let id = Id::new("faux bureau");
    let t = ctx.data(|d| d.get_temp::<TextureHandle>(id)).or_else(|| {
        let i = image::open(&f).ok()?.to_rgba8();
        let c = ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw());
        let t = ctx.load_texture("faux bureau", c, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        Some(t)
    });
    if let Some(t) = t {
        let tout = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ctx.layer_painter(LayerId::background()).image(t.id(), ctx.screen_rect(), tout, Color32::WHITE);
    }
}

/// « 23/12 », ou « 23 Dec » en anglais, où 03/12 se lirait à l'envers.
fn jour(d: &win::Date) -> String {
    const MOIS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    if langue::anglais() { format!("{} {}", d.d, MOIS[(d.mo as usize).clamp(1, 12) - 1]) } else { format!("{:02}/{:02}", d.d, d.mo) }
}

// ───────────── Détail de la mémoire ─────────────

const LIGNE_POSTE: f32 = 48.0;

/// Programmes qu'on croise sur presque tous les PC : fichier, nom, et ce que c'est.
const CONNUS: &[(&str, &str, &str)] = &[
    ("memcompression", "Mémoire compressée", "Windows y tasse ce qui sert peu"),
    ("memory compression", "Mémoire compressée", "Windows y tasse ce qui sert peu"),
    ("vmmem", "Machine virtuelle", "WSL, Docker ou l'appli Claude"),
    ("vmmemwsl", "Machine virtuelle", "WSL ou Docker"),
    ("vmmemcmzygote", "Machine virtuelle", "Bac à sable de Windows"),
    ("vmwp.exe", "Machine virtuelle", "Docker ou l'appli Claude"),
    ("claude.exe", "Claude", "À quitter avant de jouer"),
    ("msmpeng.exe", "Antivirus de Windows", "À laisser"),
    ("svchost.exe", "Services de Windows", ""),
    ("dwm.exe", "Affichage de Windows", ""),
    ("explorer.exe", "Explorateur et barre des tâches", ""),
    ("searchhost.exe", "Recherche de Windows", ""),
    ("startmenuexperiencehost.exe", "Menu Démarrer", ""),
    ("registry", "Registre de Windows", ""),
    ("msedgewebview2.exe", "Pages web intégrées", "Widgets, Teams et d'autres s'en servent"),
    ("runtimebroker.exe", "Applis du Store", ""),
    ("widgets.exe", "Widgets", ""),
    ("node.exe", "Node", "Outil de développeur"),
    ("python.exe", "Python", "Script ou outil ouvert"),
    ("javaw.exe", "Java", "Minecraft, le plus souvent"),
    ("code.exe", "Visual Studio Code", ""),
];

/// Les cinq programmes les plus gourmands, les autres réunis, puis Windows lui-même.
fn postes(mem: &win::Mem, cfg: &Config, jeux: &[Game]) -> Vec<Poste> {
    let usage = win::usage();
    let tous: u64 = usage.iter().filter(|u| u.pid != 0).map(|u| u.mem).sum();
    let catalogue = apps::catalog(&cfg.custom_apps);
    let des_jeux: Vec<String> = jeux.iter().flat_map(|g| g.processes.clone()).collect();
    let ajoutables = apps::addable(&catalogue, &des_jeux);
    let moi = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
    let mut v: Vec<Poste> = metrics::heaviest(&usage, 5)
        .into_iter()
        .map(|(exe, taille)| {
            if exe.eq_ignore_ascii_case(&moi) {
                return Poste { nom: "Plein Régime".into(), detail: mot("Cette appli", "This app"), taille };
            }
            let connu = CONNUS.iter().find(|c| c.0.eq_ignore_ascii_case(&exe));
            let appli = catalogue.iter().find(|a| a.owns(&exe));
            let jeu = jeux.iter().find(|g| g.processes.iter().any(|p| p.eq_ignore_ascii_case(&exe)));
            let nouveau = ajoutables.iter().find(|a| a.0.eq_ignore_ascii_case(&exe)).cloned();
            let sans = exe.strip_suffix(".exe").unwrap_or(&exe).to_string();
            let (nom, detail) = match (connu, appli, jeu) {
                (_, Some(a), _) => (a.label.clone(), ""),
                (Some(c), ..) => (c.1.to_string(), c.2),
                (_, _, Some(g)) => (g.name.clone(), mot("Ton jeu", "Your game")),
                _ => (nouveau.as_ref().map_or(sans, |a| a.1.clone()), ""),
            };
            Poste { nom, detail, taille }
        })
        .collect();
    let gros: u64 = v.iter().map(|p| p.taille).sum();
    v.push(Poste { nom: mot("Tous les autres programmes", "All other programs").into(), detail: "", taille: tous.saturating_sub(gros) });
    let pris = mem.total.saturating_sub(mem.free);
    if pris > tous + (64 << 20) {
        v.push(Poste { nom: mot("Windows lui-même", "Windows itself").into(), detail: mot("Pilotes, cache et réserve", "Drivers, cache and reserve"), taille: pris - tous });
    }
    v
}

/// Un vrai signe moins, de la largeur du plus.
fn signe(s: String) -> String {
    s.replace('-', "−")
}

/// Une mesure du comparatif, écrite. Dans l'ordre : images par seconde, pires moments,
/// saccades, mémoire, température.
fn chiffre(i: usize, v: f32) -> String {
    match i {
        0 | 1 => format!("{v:.0}"),
        2 if langue::anglais() => format!("{v:.1}"),
        2 => format!("{v:.1}").replace('.', ","),
        3 => format!("{:.0} %", v * 100.0),
        _ => format!("{v:.0} °C"),
    }
}

/// Ce que change le boost sur cette mesure. Calculé sur les nombres écrits : le compte tombe
/// juste.
fn ecart(i: usize, valeurs: [Option<f32>; 2]) -> String {
    let [a, b] = valeurs.map(|v| v.unwrap_or(0.0));
    signe(match i {
        3 => format!("{:+.0} %", (b * 100.0).round() - (a * 100.0).round()),
        4 => format!("{:+.0} °C", b.round() - a.round()),
        _ => format!("{:+.0} %", ((b / a.max(0.05) - 1.0) * 100.0).min(999.0)),
    })
}

fn hauteur(ctx: &Context, quoi: &str, mini: f32) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(Id::new(("hauteur", quoi)))).unwrap_or(mini)
}

fn retenir(ctx: &Context, quoi: &str, h: f32) {
    let h = h.ceil();
    if (hauteur(ctx, quoi, -1.0) - h).abs() > 0.5 {
        ctx.data_mut(|d| d.insert_temp(Id::new(("hauteur", quoi)), h));
        ctx.request_repaint();
    }
}

/// Fait défiler un contenu dans le reste de sa carte. La barre se loge dans la marge : le
/// contenu garde sa largeur. Renvoie la hauteur de carte qu'il faudrait pour tout voir.
fn defiler(ui: &mut Ui, quoi: &str, contenu: impl FnOnce(&mut Ui)) -> f32 {
    /// Place à gauche pour l'ombre des interrupteurs, coupée sinon par le défilement.
    const OMBRE: f32 = 10.0;
    let (haut_carte, debut, w) = (ui.max_rect().top() - HAUT, ui.cursor().min, ui.available_width());
    let haut = ui.max_rect().bottom() + MARGE - 8.0 - debut.y;
    let zone = Rect::from_min_size(debut - vec2(OMBRE, 0.0), vec2(w + OMBRE + MARGE - 4.0, haut));
    let mut c = ui.new_child(UiBuilder::new().max_rect(zone).layout(Layout::top_down(Align::Min)));
    let vu = ScrollArea::vertical().id_salt(quoi).max_height(haut).auto_shrink([false, true]).show(&mut c, |ui| {
        Frame::new().inner_margin(Margin { left: OMBRE as i8, right: 0, top: 4, bottom: 8 }).show(ui, |ui| {
            ui.set_width(w);
            contenu(ui);
        });
    });
    debut.y - haut_carte + vu.content_size.y + 8.0
}

/// Le nom du jeu : une ligne si possible, un peu plus petit sinon, puis deux lignes.
fn grand_titre(ui: &mut Ui, nom: &str) {
    let place = ui.available_width();
    let mise = |t: f32, lignes: usize| {
        let mut job = text::LayoutJob::simple(nom.into(), gras(t), BLANC, place);
        job.wrap.max_rows = lignes;
        ui.fonts(|f| f.layout_job(job))
    };
    let g = [(GRAND, 1), (GROS, 1)].into_iter().map(|(t, n)| mise(t, n)).find(|g| !g.elided).unwrap_or_else(|| mise(GROS, 2));
    ui.add(Label::new(g));
}

/// À la place d'un logo introuvable.
fn initiale(nom: &str) -> String {
    nom.trim_start_matches("The ").chars().next().unwrap_or('?').to_uppercase().to_string()
}

impl eframe::App for Fenetre {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self.ouverture.fenetre == 0 {
            self.ouverture.fenetre = self.ouverture.depuis();
        }
        if !self.integree {
            let e = self.moteur.clone();
            self.integree = win::own_frame(TITRE, move || quitter(&e));
        }
        if std::mem::take(&mut self.reduire) {
            if self.cfg.tray {
                // La fenêtre ne se montre qu'après cette première image.
                std::thread::spawn(|| {
                    for _ in 0..40 {
                        std::thread::sleep(Duration::from_millis(50));
                        if !win::hidden(TITRE) {
                            return win::hide(TITRE);
                        }
                    }
                });
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        }
        // Retire l'affichage comme Windows à la sortie de veille, au bout de tant de secondes.
        #[cfg(feature = "demo")]
        if let Some(n) = std::env::var("PR_PERTE").ok().and_then(|t| t.parse::<u64>().ok()) {
            #[link(name = "opengl32")]
            extern "system" {
                fn wglGetCurrentContext() -> isize;
                fn wglDeleteContext(c: isize) -> i32;
            }
            ctx.request_repaint_after(Duration::from_secs(1));
            if DEBUT.get().is_some_and(|d| d.elapsed().as_secs() >= n) {
                unsafe { wglDeleteContext(wglGetCurrentContext()) };
            }
        }
        let visible = !ctx.input(|i| i.viewport().minimized.unwrap_or(false)) && !win::put_away(TITRE);
        if visible {
            self.ajuster_zoom(ctx);
            let maxi = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            let t = ctx.screen_rect().size() * ctx.zoom_factor();
            // En plein écran, on garde la taille à reprendre en le quittant.
            let (w, h) = match self.fenetre.or(self.cfg.window) {
                Some((w, h, _)) if maxi => (w, h),
                _ => (t.x.round(), t.y.round()),
            };
            self.fenetre = Some((w, h, maxi));
            if !self.ouverte {
                // Rouverte, l'appli reprend la place de l'overlay.
                overlay::ask(false);
            }
            self.moteur.live.lock().unwrap().seen = Some(Instant::now());
        }
        self.ouverte = visible;
        // En revenant sur l'appli : une version plus récente est peut-être arrivée à côté.
        let devant = ctx.input(|i| i.focused);
        if devant && !self.devant {
            let (r, c) = (self.recente.clone(), ctx.clone());
            std::thread::spawn(move || {
                *r.lock().unwrap() = win::newer_version();
                c.request_repaint();
            });
        }
        if !devant && self.devant {
            self.noter_taille();
        }
        self.devant = devant;
        // La carte son met un instant à se réveiller : sans ça, un clic si court se perd.
        if devant && ctx.input(|i| i.pointer.velocity() != Vec2::ZERO || i.pointer.any_down()) {
            sound::stay_awake();
        }
        let recu = self.arrivee.lock().unwrap().take();
        if let Some(jeux) = recu {
            self.trouves = jeux;
            self.charge = false;
            self.ouverture.jeux = self.ouverture.depuis();
            self.fusionner();
            // Le jeu affiché d'abord, les autres ensuite.
            let (un, autres): (Vec<&Game>, Vec<&Game>) = self.jeux.iter().partition(|g| g.id == self.cfg.selected);
            un.into_iter().chain(autres).for_each(|g| self.demander_image(g));
        }
        while let Ok(l) = self.recu.try_recv() {
            // Pendant une partie, rien ne s'écrit sur le disque.
            if l.id == self.cfg.selected && l.hero.is_some() && self.moteur.phase() == Phase::Idle {
                let pareil = self.garde.as_ref().is_some_and(|g| g.0.fits(&l));
                let liste = liste_en_texte(&self.trouves);
                if !pareil || self.garde.as_ref().is_some_and(|g| g.1 != liste) {
                    self.garde = Some((remember::Mark::of(&l), liste));
                    let (l, jeux) = (l.clone(), self.trouves.clone());
                    std::thread::spawn(move || remember::keep(&l, &jeux));
                }
                self.ouverture.dire(pareil);
                if pareil && self.looks.get(&l.id).is_some_and(|t| t.bandeau.is_some()) {
                    // Déjà à l'écran, au point près : ni fondu ni nouvelle copie.
                    if let (true, Some(g)) = (l.poor, self.jeux.iter().find(|g| g.id == l.id && g.found())) {
                        if self.cherches.insert(l.id.clone()) {
                            let _ = self.a_illustrer.send(g.clone());
                        }
                    }
                    continue;
                }
            }
            if l.id == self.cfg.selected {
                // L'ancien habillage reste dessous le temps du fondu.
                let mut avant = self.look(&l.id).clone();
                if !avant.decor {
                    avant.bandeau = None;
                }
                self.looks.insert(AVANT.into(), avant);
                self.fond_avant = Some(AVANT.into());
                self.fond_a = ctx.input(|i| i.time);
            }
            if let (true, Some(g)) = (l.poor, self.jeux.iter().find(|g| g.id == l.id && g.found())) {
                if self.cherches.insert(l.id.clone()) {
                    let _ = self.a_illustrer.send(g.clone());
                }
            }
            self.ranger(ctx, l);
        }
        while let Ok(g) = self.illustres.try_recv() {
            self.demander_image(&g);
        }

        let phase = self.moteur.shown_phase();
        // Une partie suivie d'elle-même : le jeu ouvert est celui qu'on montre, une seule fois.
        let sans_boost = {
            let s = self.moteur.status.lock().unwrap();
            s.quiet.then(|| s.id.clone())
        };
        if sans_boost != self.sans_boost {
            let accueil = self.page == Page::Accueil || !visible;
            if let Some(id) = sans_boost.clone().filter(|id| accueil && *id != self.cfg.selected) {
                self.choisir(ctx, id);
            }
            self.sans_boost = sans_boost;
        }
        let fini = phase == Phase::Idle && self.moteur.status.lock().unwrap().ending.is_some();
        if phase != self.phase_vue || fini {
            if phase != Phase::Idle {
                // Un boost automatique peut concerner un autre jeu que celui affiché.
                let id = self.moteur.status.lock().unwrap().id.clone();
                if id != self.cfg.selected {
                    self.choisir(ctx, id);
                }
            }
            if phase == Phase::Idle {
                self.parties = history::load();
                self.effacees = history::older();
                self.conseils = diagnose();
                let fin = self.moteur.status.lock().unwrap().ending.take();
                if let Some(b) = fin {
                    self.fermees = b.closed.clone();
                    if b.quiet {
                        self.message = Some(b.message);
                    } else if b.played {
                        self.attente = Some(b);
                        // Le bouton de la barre des tâches clignote, sans rien imposer.
                        ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Informational));
                    } else {
                        self.message = Some(b.message.clone());
                        self.fermees_dit = b.message;
                    }
                }
            }
            self.phase_vue = phase;
        }
        if let Some(b) = self.sante.lock().unwrap().bilan.take() {
            self.message = Some(b);
        }
        // Fermer la fenêtre pendant un boost : on remet d'abord tout en état, dans un fil
        // à part pour que ça marche même si l'affichage est bloqué.
        if ctx.input(|i| i.viewport().close_requested()) && (self.moteur.phase() != Phase::Idle || self.cfg.tray || health::busy()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if health::busy() && !self.cfg.tray {
                self.dire_avis(mot("Installation en cours : l'appli se fermera à la fin.", "Installing: the app will close when it is done."));
            }
            if self.cfg.tray {
                self.se_ranger();
            } else if !self.fermeture {
                self.fermeture = true;
                self.noter_taille();
                quitter(&self.moteur);
            }
        }

        if !visible {
            return; // rien à dessiner
        }
        if self.modale.is_none() {
            if let Some(b) = self.attente.take() {
                self.ouvrir(ctx, Modale::Bilan(Box::new(b)));
            }
        }

        // Couleur et verre du moment, en fondu.
        let cible = self.accent();
        let canal = |i: usize, v: u8| ctx.animate_value_with_time(Id::new(("accent", i)), v as f32, 0.4) as u8;
        let accent = Color32::from_rgb(canal(0, cible.r()), canal(1, cible.g()), canal(2, cible.b()));
        self.vitrer();
        let (tout, fumees) = self.fumees(self.moteur.phase());
        let glace = (self.verre != win::Glass::Off).then_some(tout);
        Charte { accent, givre: self.habit().givre.id(), modele: self.modele.id(), ecran: ctx.screen_rect(), glace }.poser(ctx, Arc::new(fumees));
        self.fond(ctx);
        let haut = if self.verre == win::Glass::Off { self.habit().haut } else { [18, 19, 23] };
        if self.cadre != Some(haut) {
            self.cadre = Some(haut);
            win::paint_frame(TITRE, haut);
        }
        // En verre net, ce qu'il y a derrière l'appli gênerait la lecture d'une fenêtre : le
        // temps qu'elle est ouverte, Windows le floute.
        let force = self.verre == win::Glass::Clear && self.modale.is_some() && self.floutable.is_some_and(|f| f.1 == win::Frost::Yes);
        if force != self.flou_force {
            self.flou_force = force;
            win::set_blur(TITRE, force);
        }

        let g = self.jeu().cloned().unwrap_or_else(games::none);
        let bloque = self.modale.is_some();
        // Le même écart sous la barre qu'entre les cartes. À travers le verre, elle a un
        // panneau un peu plus haut qu'elle.
        let vitree = self.barre_vitree();
        let (dessus, dessous) = if vitree { (18, GAP as i8 + 6) } else { (12, GAP as i8) };
        TopBottomPanel::top("barre")
            .frame(Frame::new().inner_margin(Margin { left: 24, right: 24, top: dessus, bottom: dessous }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                if bloque {
                    ui.disable();
                }
                self.barre(ui)
            });
        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            if bloque {
                ui.disable();
            }
            // Un message répond à un clic : il reste sous les onglets, visible sur toutes les
            // pages, même quand on a défilé.
            if let Some(m) = self.message.clone() {
                Frame::new().inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 0 }).show(ui, |ui| {
                    let retrait = self.retire.as_ref().is_some_and(|r| r.0 == m) && self.moteur.phase() == Phase::Idle;
                    let rouvre = !retrait && !self.fermees.is_empty() && self.fermees_dit == m;
                    let action = if retrait { mot("Annuler", "Undo") } else if rouvre { mot("Rouvrir mes applis", "Reopen my apps") } else { "" };
                    match Self::bande(ui, ico::CHECK, &m, action, "OK") {
                        (true, _) if rouvre => {
                            self.rouvrir();
                            self.message = None;
                        }
                        (true, _) => self.annuler_retrait(),
                        (_, true) => self.message = None,
                        _ => {}
                    }
                });
            }
            // La barre de défilement se tient à 6 points des encadrés, pas au bord de la fenêtre.
            let au_bord = std::mem::replace(&mut ui.spacing_mut().scroll.bar_outer_margin, 24.0 - 6.0 - 7.0);
            ScrollArea::vertical().id_salt(self.page as u8).auto_shrink([false, false]).show(ui, |ui| {
                // Dans un encadré, elle garde sa place habituelle.
                ui.spacing_mut().scroll.bar_outer_margin = au_bord;
                // La molette et la barre défilent déjà ; le clavier aussi.
                let vue = ui.clip_rect().height();
                let saut = ctx.input(|i| {
                    let k = |k: Key| i.key_pressed(k) as i32 as f32;
                    (k(Key::PageUp) - k(Key::PageDown)) * vue * 0.85 + (k(Key::Home) - k(Key::End)) * 1e5
                });
                if saut != 0.0 && !bloque {
                    ui.scroll_with_delta(vec2(0.0, saut));
                }
                Frame::new().inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 24 }).show(ui, |ui| match self.page {
                    Page::Accueil => self.accueil(ui, &g, phase),
                    Page::Jeux => self.grille(ui, phase == Phase::Idle),
                    Page::Reglages => {
                        self.bandes(ui, false);
                        self.reglages(ui, &g)
                    }
                    Page::Historique => self.historique(ui),
                    Page::Windows => {
                        self.bandes(ui, false);
                        self.windows(ui, phase == Phase::Idle)
                    }
                });
            });
        });
        self.modale(ctx, &g);
        self.avis(ctx);
        self.viser(ctx, self.moteur.phase());
        #[cfg(feature = "demo")]
        relever_textes(ctx);
    }

    /// Vide là où l'on voit à travers la fenêtre, plein sinon.
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        if self.verre == win::Glass::Off { NOIR.to_normalized_gamma_f32() } else { [0.0; 4] }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.noter_taille();
    }
}

/// Pour les essais : note chaque texte dessiné (place, taille, couleur), puis l'efface si
/// `PR_TEXTES`.nu existe. Une capture avec et une sans donnent le contraste réel.
#[cfg(feature = "demo")]
fn relever_textes(ctx: &Context) {
    use eframe::egui::{layers::ShapeIdx, LayerId, Shape};
    let Ok(vers) = std::env::var("PR_TEXTES") else { return };
    let nu = std::path::Path::new(&format!("{vers}.nu")).exists();
    fn lire(f: &mut Shape, coupe: Rect, couche: usize, nu: bool, out: &mut String) {
        match f {
            Shape::Vec(v) => v.iter_mut().for_each(|f| lire(f, coupe, couche, nu, out)),
            Shape::Text(t) => {
                let s = t.galley.job.sections.first();
                let c = s.map_or(t.fallback_color, |s| if s.format.color == Color32::PLACEHOLDER { t.fallback_color } else { s.format.color });
                let c = t.override_text_color.unwrap_or(c).gamma_multiply(t.opacity_factor);
                let taille = s.map_or(0.0, |s| s.format.font_id.size);
                for r in &t.galley.rows {
                    let b = r.rect.translate(t.pos.to_vec2()).intersect(coupe);
                    let mots: String = r.glyphs.iter().map(|g| g.chr).collect();
                    if b.width() > 1.0 && b.height() > 4.0 && !mots.trim().is_empty() {
                        out.push_str(&format!("{couche}\t{}\t{}\t{}\t{}\t{taille}\t{}\t{}\t{}\t{}\t{mots}\n", b.min.x, b.min.y, b.max.x, b.max.y, c.r(), c.g(), c.b(), c.a()));
                    }
                }
                if nu {
                    *f = Shape::Noop;
                }
            }
            _ => {}
        }
    }
    let mut couches = vec![LayerId::background()];
    couches.extend(ctx.memory(|m| m.layer_ids().filter(|l| *l != LayerId::background()).collect::<Vec<_>>()));
    let mut out = String::new();
    ctx.graphics_mut(|g| {
        for (n, l) in couches.into_iter().enumerate() {
            let p = g.entry(l);
            let combien = p.all_entries().len();
            for i in 0..combien {
                p.mutate_shape(ShapeIdx(i), |c| lire(&mut c.shape, c.clip_rect, n, nu, &mut out));
            }
        }
    });
    if !nu {
        let _ = std::fs::write(vers, out);
    }
}
