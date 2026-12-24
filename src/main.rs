#![windows_subsystem = "windows"]

use pleinregime::langue::mot;
use eframe::egui;
use pleinregime::ui::{Fenetre, GRANDE, MINIMUM, TITRE};
use pleinregime::{config, engine, win};

/// Taille et place de la fenêtre, en points : celle de la dernière fois, sinon une
/// taille confortable pour cet écran. Toujours entre ses bords et la barre des tâches.
fn place(last: Option<egui::Vec2>) -> (egui::Vec2, egui::Pos2) {
    const CADRE: egui::Vec2 = egui::vec2(16.0, 8.0);
    let e = win::screen_scale();
    let a = win::work_area(0, 0).unwrap_or([0, 0, 1920, 1040]).map(|v| v as f32 / e);
    let libre = egui::vec2(a[2] - a[0], a[3] - a[1]);
    let dispo = libre - CADRE - egui::vec2(16.0, 12.0);
    // Sur un écran assez grand, la fenêtre et ses textes s'agrandissent un peu.
    let z = ((dispo / GRANDE).min_elem() * 0.92).clamp(1.0, 1.25);
    let taille = last.unwrap_or(GRANDE * z).min(dispo).max(MINIMUM);
    let coin = egui::pos2(a[0], a[1]) + ((libre - taille - CADRE) / 2.0).max(egui::Vec2::ZERO);
    (taille, coin)
}

fn main() {
    if !win::single_instance(TITRE) {
        return;
    }
    // Un plantage laisse une trace dans le journal, que le diagnostic reprend.
    std::panic::set_hook(Box::new(|i| config::log(&format!("ARRÊT INATTENDU : {i}"))));
    let reduit = std::env::args().any(|a| a == "--reduit");
    let message = engine::recover();
    let derniere = config::Config::load().window;
    #[allow(unused_mut)]
    let (mut taille, coin) = place(derniere.map(|w| egui::vec2(w.0, w.1)));
    // Taille imposée, seulement pour les captures d'écran de test.
    #[cfg(feature = "demo")]
    if let Some((w, h)) = std::env::var("PR_TAILLE").ok().and_then(|t| t.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap()))) {
        taille = egui::vec2(w, h);
    }
    let icone = egui::IconData { rgba: include_bytes!("../assets/icone64.rgba").to_vec(), width: 64, height: 64 };
    // Notre barre remplace celle de Windows, dont la hauteur serait comptée en plus.
    let barre = egui::vec2(0.0, win::title_bar_height());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITRE)
            .with_icon(icone)
            .with_inner_size(taille - barre)
            .with_position(coin)
            .with_maximized(derniere.is_some_and(|w| w.2))
            .with_min_inner_size(MINIMUM - barre),
        ..Default::default()
    };
    let r = eframe::run_native(TITRE, options, Box::new(move |cc| Ok(Box::new(Fenetre::new(cc, message, reduit)))));
    if let Err(e) = r {
        config::log(&format!("affichage impossible : {e}"));
        win::error_box(TITRE, mot("La fenêtre n'a pas pu s'afficher. Mets à jour le pilote de ta carte graphique, puis réessaie.", "The window could not be shown. Update your graphics card driver, then try again."));
    }
}
