//! Mise à jour : lit la dernière version publiée sur GitHub, la télécharge, la vérifie et la
//! pose à côté de celle-ci. Rien n'est lancé sans un clic.
//!
//! Chaque publication porte une fiche, `version.txt` : une signature, puis la version, la
//! taille et l'empreinte du programme. La clé qui signe n'est pas dans le dépôt : même avec le
//! compte GitHub, personne ne peut faire accepter un autre programme.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use ed25519_compact::{PublicKey, Signature};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::config::log;
use crate::win;

const DEPOT: &str = "https://github.com/zBlond/plein-regime/releases";
/// Le même dépôt par son numéro, qui ne change pas si le compte ou le dépôt change de nom.
const NUMERO: &str = "https://api.github.com/repositories/1510323360";
const CLE: &str = "661e1e0af77933419db67dfe21c94bf1ad23adf3cc2996f037508d82a544de65";
/// Suit le réglage « Mises à jour automatiques ».
pub static ON: AtomicBool = AtomicBool::new(true);
/// Au-delà, ce n'est pas notre programme.
const MAX: usize = 60 << 20;

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Fiche {
    app: String,
    version: String,
    size: usize,
    sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Etat {
    /// Celle-ci est la dernière.
    AJour,
    /// Téléchargée, vérifiée, prête à ouvrir.
    Prete(PathBuf, String),
    /// Pas de réponse, ou une fiche illisible.
    Injoignable,
    /// La signature ou l'empreinte ne correspond pas : rien n'est gardé.
    Refusee,
}

/// Dernière version vérifiée et son empreinte, relue juste avant de l'ouvrir.
static VERIFIEE: Mutex<Option<(PathBuf, [u8; 32])>> = Mutex::new(None);

fn hexa<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N || !s.is_ascii() {
        return None;
    }
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// La fiche, seulement si elle est signée avec `cle`.
fn lire(texte: &[u8], cle: &str) -> Option<Fiche> {
    let coupe = texte.iter().position(|b| *b == b'\n')?;
    let signature = Signature::new(hexa(std::str::from_utf8(&texte[..coupe]).ok()?.trim())?);
    let reste = &texte[coupe + 1..];
    PublicKey::new(hexa(cle)?).verify(reste, &signature).ok()?;
    serde_json::from_slice(reste).ok().filter(|f: &Fiche| f.app == "plein-regime" && numero(&f.version).is_some())
}

/// « 2.10 » ou « 2.9.2 », dans le format des versions de Windows. Rien d'autre que des
/// chiffres : ce texte sert à former une adresse et un nom de fichier.
fn numero(v: &str) -> Option<u64> {
    let n: Vec<u16> = v.split('.').map(|p| p.parse().ok().filter(|_| p.bytes().all(|b| b.is_ascii_digit()))).collect::<Option<_>>()?;
    (2..=3).contains(&n.len()).then(|| (0..4).fold(0, |a, i| a << 16 | n.get(i).copied().unwrap_or(0) as u64))
}

fn empreinte(octets: &[u8]) -> [u8; 32] {
    Sha256::digest(octets).into()
}

fn depot() -> String {
    // Seulement pour les essais : un faux GitHub sur ce PC.
    #[cfg(feature = "demo")]
    if let Ok(s) = std::env::var("PR_DEPOT") {
        return s;
    }
    DEPOT.into()
}

/// Cherche une version plus récente et la prépare. À faire hors d'une partie.
pub fn chercher() -> Etat {
    let e = tenter().unwrap_or_else(|e| e);
    log(&match &e {
        Etat::Prete(_, v) => format!("mise à jour : la {v} est prête"),
        Etat::AJour => "mise à jour : déjà la dernière version".into(),
        Etat::Injoignable => "mise à jour : GitHub ne répond pas".into(),
        Etat::Refusee => "mise à jour : fichier refusé, signature ou empreinte fausse".into(),
    });
    e
}

/// Adresse actuelle du dépôt, demandée à GitHub par son numéro.
fn demenage() -> Option<String> {
    #[derive(Deserialize)]
    struct Depot {
        html_url: String,
    }
    #[cfg(feature = "demo")]
    let numero = std::env::var("PR_NUMERO").unwrap_or(NUMERO.into());
    #[cfg(not(feature = "demo"))]
    let numero = NUMERO;
    let d: Depot = serde_json::from_slice(&win::download(&numero, 200_000)?).ok()?;
    let ok = d.html_url.starts_with("https://github.com/") || cfg!(feature = "demo");
    ok.then(|| format!("{}/releases", d.html_url))
}

fn tenter() -> Result<Etat, Etat> {
    let fiche = |d: &str| win::download(&format!("{d}/latest/download/version.txt"), 4096);
    let mut depot = depot();
    let texte = match fiche(&depot) {
        Some(t) => t,
        None => {
            depot = demenage().filter(|d| *d != depot).ok_or(Etat::Injoignable)?;
            fiche(&depot).ok_or(Etat::Injoignable)?
        }
    };
    let f = lire(&texte, CLE).ok_or(Etat::Refusee)?;
    let (v, moi) = (numero(&f.version).ok_or(Etat::Refusee)?, std::env::current_exe().map_err(|_| Etat::Injoignable)?);
    // Jamais de retour en arrière, même signé. La version vient du programme lui-même : son
    // fichier a pu être déplacé pendant qu'il tourne.
    if v <= numero(env!("CARGO_PKG_VERSION")).unwrap_or(u64::MAX) {
        return Ok(Etat::AJour);
    }
    let attendue: [u8; 32] = hexa(&f.sha256).ok_or(Etat::Refusee)?;
    let nom = format!("PleinRegime-{}.exe", f.version);
    let la = moi.parent().ok_or(Etat::Injoignable)?.join(&nom);
    if !std::fs::read(&la).is_ok_and(|o| empreinte(&o) == attendue) {
        if f.size > MAX {
            return Err(Etat::Refusee);
        }
        let octets = win::download(&format!("{depot}/download/v{}/{nom}", f.version), f.size).ok_or(Etat::Injoignable)?;
        if octets.len() != f.size || empreinte(&octets) != attendue {
            return Err(Etat::Refusee);
        }
        // Écrit à côté puis renommé : jamais de programme à moitié copié.
        let part = la.with_extension("part");
        let pose = std::fs::write(&part, &octets).is_ok() && win::file_version(&part.to_string_lossy()) == Some(v) && std::fs::rename(&part, &la).is_ok();
        if !pose {
            let _ = std::fs::remove_file(&part);
            return Err(Etat::Injoignable);
        }
    }
    *VERIFIEE.lock().unwrap() = Some((la.clone(), attendue));
    Ok(Etat::Prete(la, f.version))
}

/// Le fichier est-il encore celui qu'on a vérifié ? Vrai aussi pour une version que
/// l'utilisateur a posée lui-même à côté : elle ne vient pas d'ici.
pub fn intacte(p: &Path) -> bool {
    match &*VERIFIEE.lock().unwrap() {
        Some((q, e)) if q == p => std::fs::read(p).is_ok_and(|o| empreinte(&o) == *e),
        _ => true,
    }
}

/// Range l'ancienne version dans un sous-dossier, une fois la nouvelle ouverte. Elle n'est
/// jamais supprimée : on peut toujours y revenir.
pub fn ranger(ancienne: &Path, dossier: &str) -> bool {
    let Ok(moi) = std::env::current_exe() else { return false };
    let (Some(d), Some(nom)) = (ancienne.parent(), ancienne.file_name()) else { return false };
    if ancienne == moi || moi.parent() != Some(d) || !est_nous(ancienne) {
        return false;
    }
    let range = rangement(d, dossier);
    let vers = range.join(nom);
    !vers.exists() && std::fs::create_dir_all(&range).is_ok() && std::fs::rename(ancienne, vers).is_ok()
}

fn est_nous(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    n.starts_with("pleinregime") && n.ends_with(".exe")
}

/// Le dossier où d'autres anciennes versions sont déjà rangées : à côté, un cran plus haut, ou
/// dans un dossier voisin. À défaut, à côté.
fn rangement(d: &Path, dossier: &str) -> PathBuf {
    let ici = d.join(dossier);
    let sert = |p: &PathBuf| std::fs::read_dir(p).is_ok_and(|l| l.flatten().any(|e| est_nous(&e.path())));
    let voisins = d.parent().and_then(|h| std::fs::read_dir(h).ok()).into_iter().flatten().flatten().map(|e| e.path().join(dossier));
    let haut = d.parent().map(|h| h.join(dossier));
    std::iter::once(ici.clone()).chain(haut).chain(voisins).find(sert).unwrap_or(ici)
}

/// Essai sur de vrais dossiers : `Rendu` et `Travail/Anciennes versions`, côte à côte.
pub fn rangement_check() -> bool {
    let t = std::env::temp_dir().join(format!("pleinregime-essai-{}", std::process::id()));
    let (rendu, vieux, autre) = (t.join("Rendu"), t.join("Travail").join("Vieux"), t.join("Alize").join("Vieux"));
    let ok = [&rendu, &vieux, &autre].iter().all(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(autre.join("Alize.exe"), b"").is_ok() && {
        let seul = rangement(&rendu, "Vieux") == rendu.join("Vieux");
        seul && std::fs::write(vieux.join("PleinRegime-2.0.exe"), b"").is_ok() && rangement(&rendu, "Vieux") == vieux
    };
    let _ = std::fs::remove_dir_all(&t);
    ok
}

pub fn self_check() -> bool {
    // Fiche signée avec une clé d'essai, faite par `outils/publier.py`.
    const ESSAI: &str = "a969f50addd1a338b82e17d886c36b2c5d27d13c5b2c91db7357b3a6414d309e";
    const FICHE: &str = "2dfc24ebdcb947112209ef545c28eed495fe70550b0752b4ce334ce8e392b22de5461ba46815ce174ca8c016c4a8afbf1a712a52cf75072108e8c257599b9b09\n{\"app\": \"plein-regime\", \"version\": \"9.8.7\", \"size\": 5, \"sha256\": \"71b4e190fc7a0aa86f24cb18d88c09bfd8a45292f1ae434fac3c0351f4d838d3\"}";
    let bonne = lire(FICHE.as_bytes(), ESSAI);
    bonne.as_ref().is_some_and(|f| f.version == "9.8.7" && f.size == 5)
        && lire(FICHE.replace("9.8.7", "9.8.8").as_bytes(), ESSAI).is_none()
        && lire(FICHE.as_bytes(), CLE).is_none()
        && lire(b"", ESSAI).is_none()
        && lire(b"\n{}", ESSAI).is_none()
        && hexa::<32>(CLE).is_some_and(|c| PublicKey::new(c).verify(b"", &Signature::new([0; 64])).is_err())
        && numero("2.10") > numero("2.9.2")
        && numero("2.10") == Some(2 << 48 | 10 << 32)
        && ["", "2", "2.x", "2.1.0.0", "../2.1", "+2.1", "2.70000"].iter().all(|v| numero(v).is_none())
}
