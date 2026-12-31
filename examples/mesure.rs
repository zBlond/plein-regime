use pleinregime::{engine, games, history, images, laptop, theme, win};
use std::time::Instant;
fn m<T>(n: &str, f: impl FnOnce() -> T) -> T { let t = Instant::now(); let r = f(); println!("{n:<34} {:>7.1} ms", t.elapsed().as_secs_f64() * 1000.0); r }
fn main() {
    m("modes d'ecran", || win::all_modes().len());
    m("diagnose", || engine::diagnose().len());
    m("historique", || history::load().len());
    m("portable", laptop::tip);
    m("textures relief", || (theme::modele(), theme::ombre_lecture()));
    m("fond neutre", || images::prepare(&games::none(), None, true));
    m("jeux", || games::detect().len());
    for f in std::env::args().skip(1) {
        let g = games::Game { id: "x".into(), hero: f.clone(), ..games::none() };
        m(&format!("image complete {}", f.rsplit(['/', '\\']).next().unwrap()), || images::prepare(&g, None, true));
        m("  la meme, sans le bandeau", || images::prepare(&g, None, false));
    }
}
