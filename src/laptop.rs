//! PC portable : le mode rapide du constructeur, et comment l'atteindre.

use crate::langue::mot;
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

use crate::history::Play;
use crate::win;

/// (marque, modèle), écrits par le constructeur dans le BIOS.
pub fn model() -> (String, String) {
    // Portable imposé, seulement pour les captures d'écran de test.
    #[cfg(feature = "demo")]
    if let Ok(m) = std::env::var("PR_PORTABLE") {
        return (m.clone(), m);
    }
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("HARDWARE\\DESCRIPTION\\System\\BIOS").ok();
    let get = |n: &str| k.as_ref().and_then(|k| k.get_value::<String, _>(n).ok()).unwrap_or_default();
    // Lenovo met un code dans le nom du produit, et le vrai nom dans la version.
    (get("SystemManufacturer"), format!("{} {}", get("SystemProductName"), get("SystemVersion")).trim().to_string())
}

/// Le geste à faire, ou rien si ce n'est pas un portable.
pub fn tip() -> Option<&'static str> {
    let (maker, model) = model();
    let portable = win::is_laptop() || cfg!(feature = "demo") && std::env::var("PR_PORTABLE").is_ok();
    portable.then(|| tip_for(&maker, &model))
}

fn tip_for(maker: &str, model: &str) -> &'static str {
    let (m, p) = (maker.to_lowercase(), model.to_lowercase());
    let has = |s: &str| m.contains(s) || p.contains(s);
    if has("lenovo") {
        mot("touches Fn + Q", "Fn + Q keys")
    } else if has("asus") {
        "Armoury Crate, Turbo"
    } else if has("alienware") {
        "Alienware Command Center"
    } else if has("dell") {
        // Les Dell de jeu ont une touche faite pour ça ; les autres, une appli.
        if ["g15", "g16", "g3 ", "g5 ", "g7 "].iter().any(|x| p.contains(x)) { mot("touche G du clavier", "the G key on the keyboard") } else { mot("appli MyDell", "MyDell app") }
    } else if has("omen") || has("victus") || m.starts_with("hp") || has("hewlett") {
        "OMEN Gaming Hub"
    } else if has("predator") {
        "PredatorSense"
    } else if has("acer") {
        "NitroSense"
    } else if has("micro-star") || m.starts_with("msi") {
        "MSI Center"
    } else if has("gigabyte") || has("aorus") {
        "Gigabyte Control Center"
    } else if has("razer") {
        "Razer Synapse"
    } else {
        mot("appli du constructeur", "the maker's app")
    }
}

/// Watts que ce modèle de carte atteint dans un portable bien réglé.
pub fn usual_watts(card: &str) -> Option<f32> {
    const KNOWN: &[(&str, f32)] = &[
        ("RTX 3050", 75.0),
        ("RTX 3060", 115.0),
        ("RTX 3070", 115.0),
        ("RTX 3080", 130.0),
        ("RTX 4050", 100.0),
        ("RTX 4060", 115.0),
        ("RTX 4070", 115.0),
        ("RTX 4080", 150.0),
        ("RTX 4090", 150.0),
        ("RTX 5050", 100.0),
        ("RTX 5060", 100.0),
        ("RTX 5070", 100.0),
        ("RTX 5080", 150.0),
        ("RTX 5090", 150.0),
    ];
    KNOWN.iter().find(|(n, _)| card.contains("Laptop") && card.contains(n)).map(|k| k.1)
}

/// Où en est la carte graphique d'un portable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// À son maximum connu.
    Full,
    /// Elle a déjà eu plus de watts sur ce PC : le mode du portable la bride.
    Held,
    /// En dessous de ce que ce modèle atteint souvent. C'est peut-être voulu
    /// par le constructeur : on propose d'essayer, sans l'affirmer.
    Maybe,
}

/// Watts vus sur ce PC : le plus haut, et sur combien de parties.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub best: f32,
    pub plays: usize,
}

pub fn seen(plays: &[Play]) -> Seen {
    plays.iter().filter_map(|p| p.watts).fold(Seen::default(), |s, w| Seen { best: s.best.max(w), plays: s.plays + 1 })
}

pub fn power(limit: f32, card: &str, seen: Seen) -> Option<Power> {
    let usual = usual_watts(card)?;
    Some(if seen.best > limit * 1.12 {
        Power::Held
    // Toujours la même limite, partie après partie : c'est celle de ce PC.
    } else if limit >= usual * 0.86 || seen.plays >= 4 {
        Power::Full
    } else {
        Power::Maybe
    })
}

pub fn self_check() -> bool {
    tip_for("LENOVO", "82JU Legion 5 15ACH6H") == mot("touches Fn + Q", "Fn + Q keys")
        && tip_for("ASUSTeK COMPUTER INC.", "ASUS TUF Gaming F15") == "Armoury Crate, Turbo"
        && tip_for("HP", "Victus by HP Laptop 16") == "OMEN Gaming Hub"
        && tip_for("Dell Inc.", "Dell G15 5510") == mot("touche G du clavier", "the G key on the keyboard")
        && tip_for("Acer", "Nitro AN515-57") == "NitroSense"
        && usual_watts("NVIDIA GeForce RTX 3060 Laptop GPU") == Some(115.0)
        && usual_watts("NVIDIA GeForce RTX 3060").is_none()
        && [(60.0, 80.0, 2), (80.0, 80.0, 1), (80.0, 80.0, 5), (115.0, 115.0, 1)].map(|(l, best, plays)| {
            power(l, "NVIDIA GeForce RTX 3060 Laptop GPU", Seen { best, plays })
        }) == [Some(Power::Held), Some(Power::Maybe), Some(Power::Full), Some(Power::Full)]
}
