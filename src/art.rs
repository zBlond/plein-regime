//! Image large de chaque jeu, pour la grande carte de l'accueil.
//!
//! Celle du PC d'abord : Steam et certains jeux en livrent une. Sinon, on prend une
//! fois pour toutes l'image officielle, celle de la page du jeu dans le Microsoft
//! Store ou sur Steam, et on la garde. L'appli n'utilise Internet que pour ça et pour ses mises à jour.

use std::path::PathBuf;

use image::imageops::{self, FilterType};
use serde_json::Value;

use crate::config::{data_dir, log};
use crate::games::Game;
use crate::win;

/// Fiche du jeu dans le Microsoft Store.
const STORE: &[(&str, &str)] = &[("valorant", "9NKCCHCFTHV2"), ("roblox", "9NBLGGGZM6WM"), ("tlauncher", "9NXP44L49SHJ")];
/// Fiche Steam des jeux qu'on peut aussi avoir sans Steam.
const STEAM: &[(&str, &str)] = &[("wuwa", "3513350"), ("7ds", "3679080")];
/// Largeur gardée : nette même en plein écran.
const WIDTH: u32 = 1600;

/// Assez large et assez grande pour couvrir la carte sans devenir floue.
pub fn wide(w: u32, h: u32) -> bool {
    w >= 800 && w * 10 >= h * 13
}

fn file(g: &Game) -> PathBuf {
    let name: String = g.id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(60).collect();
    data_dir().join("images").join(format!("{name}.jpg"))
}

/// Image déjà téléchargée. Vide s'il n'y en a pas.
pub fn kept(g: &Game) -> String {
    let f = file(g);
    if f.is_file() { f.to_string_lossy().into_owned() } else { String::new() }
}

/// Télécharge l'image officielle du jeu. Vrai si une nouvelle image est prête.
pub fn fetch(g: &Game) -> bool {
    if !kept(g).is_empty() {
        return false;
    }
    let Some(picture) = official(g) else { return false };
    let f = file(g);
    let _ = std::fs::create_dir_all(f.parent().unwrap_or(&f));
    // À côté d'abord : une coupure ne doit pas laisser une moitié d'image.
    let part = f.with_extension("part");
    let ok = picture.save_with_format(&part, image::ImageFormat::Jpeg).is_ok() && std::fs::rename(&part, &f).is_ok();
    log(&format!("image de {} : {}", g.name, if ok { "téléchargée" } else { "non enregistrée" }));
    ok
}

/// Une adresse web, remplacée par celle du serveur de test dans la version d'essai.
fn site(url: &str) -> String {
    #[cfg(feature = "demo")]
    if let (Ok(t), Some(p)) = (std::env::var("PR_SERVEUR"), url.strip_prefix("https://")) {
        return format!("{t}/{p}");
    }
    url.to_string()
}

fn picture(url: &str) -> Option<image::RgbImage> {
    let bytes = win::download(&site(url), 16 << 20)?;
    let i = image::load_from_memory(&bytes).ok()?.to_rgb8();
    let (w, h) = i.dimensions();
    if !wide(w, h) {
        return None;
    }
    Some(if w > WIDTH { imageops::resize(&i, WIDTH, (h as f32 * WIDTH as f32 / w as f32) as u32, FilterType::Triangle) } else { i })
}

/// L'image officielle, si on sait où la chercher.
fn official(g: &Game) -> Option<image::RgbImage> {
    let page = |url: &str| -> Option<Value> { serde_json::from_slice(&win::download(&site(url), 4 << 20)?).ok() };
    if let Some((_, id)) = STORE.iter().find(|s| s.0 == g.id) {
        let url = format!("https://displaycatalog.mp.microsoft.com/v7.0/products?bigIds={id}&market=US&languages=en-US");
        return from_store(&page(&url)?).iter().take(3).find_map(|u| picture(u));
    }
    let own = g.id.strip_prefix("steam:").or_else(|| g.target.strip_prefix("steam://rungameid/"));
    let id = own.or_else(|| STEAM.iter().find(|s| s.0 == g.id).map(|s| s.1))?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    picture(&format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/library_hero.jpg")).or_else(|| {
        // Les jeux récents rangent la leur ailleurs : à défaut, leur première capture.
        let v = page(&format!("https://store.steampowered.com/api/appdetails?appids={id}&filters=screenshots"))?;
        picture(&from_steam(&v, id)?)
    })
}

/// Images d'une fiche du Microsoft Store. La première catégorie est prévue pour
/// recevoir du texte : ni titre ni logo dessus.
fn from_store(v: &Value) -> Vec<String> {
    let Some(images) = v["Products"][0]["LocalizedProperties"][0]["Images"].as_array() else { return vec![] };
    let mut out = vec![];
    for kind in ["SuperHeroArt", "Screenshot", "TitledHeroArt", "Hero"] {
        for i in images.iter().filter(|i| i["ImagePurpose"] == kind) {
            let (w, h) = (i["Width"].as_u64().unwrap_or(0) as u32, i["Height"].as_u64().unwrap_or(0) as u32);
            let uri = i["Uri"].as_str().unwrap_or("");
            if let (true, Some(u)) = (wide(w, h), uri.strip_prefix("//store-images.s-microsoft.com/")) {
                out.push(format!("https://store-images.s-microsoft.com/{u}?w={WIDTH}&h={}&q=90", h * WIDTH / w));
            }
        }
    }
    out
}

fn from_steam(v: &Value, id: &str) -> Option<String> {
    let first = v[id]["data"]["screenshots"][0]["path_full"].as_str()?;
    let host = first.strip_prefix("https://")?.split('/').next()?;
    host.ends_with(".steamstatic.com").then(|| first.to_string())
}

pub fn self_check() -> bool {
    let v: Value = serde_json::from_str(
        r#"{"Products":[{"LocalizedProperties":[{"Images":[
        {"ImagePurpose":"Poster","Width":1440,"Height":2160,"Uri":"//store-images.s-microsoft.com/image/a"},
        {"ImagePurpose":"Screenshot","Width":1920,"Height":1080,"Uri":"//store-images.s-microsoft.com/image/b"},
        {"ImagePurpose":"SuperHeroArt","Width":3840,"Height":2160,"Uri":"//store-images.s-microsoft.com/image/c"},
        {"ImagePurpose":"Hero","Width":2400,"Height":1200,"Uri":"//ailleurs.example/image/d"}]}]}]}"#,
    )
    .unwrap_or_default();
    let s: Value = serde_json::from_str(r#"{"42":{"data":{"screenshots":[{"path_full":"https://shared.akamai.steamstatic.com/x/ss.1920x1080.jpg?t=1"}]}}}"#).unwrap_or_default();
    from_store(&v) == [
        "https://store-images.s-microsoft.com/image/c?w=1600&h=900&q=90",
        "https://store-images.s-microsoft.com/image/b?w=1600&h=900&q=90",
    ] && from_steam(&s, "42").as_deref() == Some("https://shared.akamai.steamstatic.com/x/ss.1920x1080.jpg?t=1")
        && from_steam(&s, "43").is_none()
        && wide(1920, 1080)
        && !wide(600, 900)
}
