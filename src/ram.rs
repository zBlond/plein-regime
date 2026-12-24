//! Barrettes de mémoire, lues dans la fiche que le BIOS donne à Windows.
//! C'est la même source que « Emplacements utilisés » du gestionnaire des tâches.

use crate::langue::mot;
use std::sync::OnceLock;

use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots {
    /// Taille de chaque barrette, en Mo.
    pub sticks: Vec<u64>,
    /// « DDR4 », ou vide si le BIOS ne le dit pas.
    pub kind: &'static str,
    pub speed: u16,
    /// Emplacements vides.
    pub free: usize,
    /// Petit format, celui des portables.
    pub small: bool,
    /// Puces soudées : elles ne se remplacent pas.
    pub soldered: bool,
}

/// Rien si le BIOS ne décrit pas la mémoire.
pub fn slots() -> Option<&'static Slots> {
    static S: OnceLock<Option<Slots>> = OnceLock::new();
    S.get_or_init(|| {
        const RSMB: u32 = u32::from_be_bytes(*b"RSMB");
        unsafe {
            let n = GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0);
            let mut b = vec![0u8; n as usize];
            let got = GetSystemFirmwareTable(RSMB, 0, b.as_mut_ptr(), n);
            // Huit octets d'en-tête, puis les fiches.
            (got > 8 && got <= n).then(|| parse(&b[8..got as usize])).filter(|s| !s.sticks.is_empty())
        }
    })
    .as_ref()
}

fn word(d: &[u8], at: usize) -> u16 {
    d.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn parse(table: &[u8]) -> Slots {
    let mut s = Slots::default();
    let (mut arrays, mut sockets, mut soldered) = (vec![], 0, 0);
    let (mut empty, mut empty_sockets) = (0, 0);
    let mut at = 0;
    while at + 4 <= table.len() {
        let (kind, len) = (table[at], table[at + 1] as usize);
        if len < 4 || at + len > table.len() {
            break;
        }
        let d = &table[at..at + len];
        match kind {
            // Un ensemble d'emplacements : on garde la mémoire du système, pas les caches.
            16 if d.get(5) == Some(&3) => arrays.push(word(d, 2)),
            17 if len >= 0x13 && (arrays.is_empty() || arrays.contains(&word(d, 4))) => {
                let (form, sort) = (d[0x0E], d[0x12]);
                let socket = matches!(form, 0x09 | 0x0D);
                let size = match word(d, 0x0C) {
                    0 => 0,
                    0xFFFF => 0xFFFF_FFFF, // présente, taille inconnue
                    0x7FFF => (word(d, 0x1C) as u64 | (word(d, 0x1E) as u64) << 16) & 0x7FFF_FFFF,
                    v if v & 0x8000 != 0 => (v & 0x7FFF) as u64 / 1024,
                    v => v as u64,
                };
                if size == 0 {
                    empty += 1;
                    empty_sockets += socket as usize;
                } else {
                    s.sticks.push(if size == 0xFFFF_FFFF { 0 } else { size });
                    sockets += socket as usize;
                    s.small |= form == 0x0D;
                    s.speed = s.speed.max(word(d, 0x15));
                    let (name, low) = match sort {
                        0x18 => ("DDR3", false),
                        0x1A => ("DDR4", false),
                        0x22 => ("DDR5", false),
                        0x1B..=0x1E | 0x23 => ("", true),
                        _ => ("", false),
                    };
                    if !name.is_empty() {
                        s.kind = name;
                    }
                    soldered += (low || matches!(form, 0x0B | 0x10)) as usize;
                }
            }
            127 => break,
            _ => {}
        }
        // Après la fiche viennent ses textes, finis par deux zéros.
        let mut end = at + len;
        while end + 1 < table.len() && (table[end], table[end + 1]) != (0, 0) {
            end += 1;
        }
        at = end + 2;
    }
    s.soldered = !s.sticks.is_empty() && soldered == s.sticks.len();
    // Un emplacement vide ne compte que s'il peut vraiment recevoir une barrette.
    s.free = if empty_sockets > 0 { empty_sockets } else if sockets > 0 { empty } else { 0 };
    s
}

/// Ce qui règle vraiment le problème quand le PC n'a que 8 Go.
pub fn remedy() -> String {
    advise(slots())
}

fn advise(s: Option<&Slots>) -> String {
    let Some(s) = s else { return mot("Le vrai remède : passer à 16 Go.", "The real cure: go up to 16 GB.").into() };
    let sort = match (s.kind, s.small) {
        ("", _) => String::new(),
        (k, true) => dire!(" ({k}, format portable)", " ({k}, laptop size)"),
        (k, false) => format!(" ({k})"),
    };
    if s.free > 0 {
        dire!("Le vrai remède : une barrette de 8 Go de plus{sort}. Windows voit un emplacement libre.", "The real cure: one more 8 GB stick{sort}. Windows sees a free slot.")
    } else if s.soldered {
        mot("Ta mémoire est soudée : elle ne peut pas être agrandie.", "Your memory is soldered: it cannot be upgraded.").into()
    } else {
        dire!("Le vrai remède : passer à 16 Go en changeant {}{sort}.", "The real cure: go up to 16 GB by replacing {}{sort}.", if s.sticks.len() == 1 { mot("la barrette", "the stick") } else { mot("les barrettes", "the sticks") })
    }
}

/// Pour le fichier de diagnostic.
pub fn describe() -> String {
    let Some(s) = slots() else { return "non décrites par le BIOS".into() };
    let sizes: Vec<String> = s.sticks.iter().map(|m| format!("{:.0} Go", *m as f32 / 1024.0)).collect();
    format!("{} {} {} MHz, {} emplacement(s) libre(s), soudée {}", sizes.join(" + "), s.kind, s.speed, s.free, s.soldered)
}

pub fn self_check() -> bool {
    let stick = |handle: u8, size: u16, form: u8, sort: u8| {
        let mut d = vec![0u8; 0x28];
        d[0] = 17;
        d[1] = 0x28;
        d[2] = handle;
        d[4..6].copy_from_slice(&0x1000u16.to_le_bytes());
        d[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
        d[0x0E] = form;
        d[0x12] = sort;
        d[0x15..0x17].copy_from_slice(&3200u16.to_le_bytes());
        d.extend(b"DIMM 0\0BANK 0\0\0");
        d
    };
    let table = |sticks: &[Vec<u8>]| {
        // Une fiche sans texte, l'ensemble d'emplacements, les barrettes, la fin.
        let mut t = vec![0u8, 4, 0, 0, 0, 0];
        t.extend([16, 0x0F, 0x00, 0x10, 3, 3, 3, 0, 0, 0, 0, 0xFE, 0xFF, 2, 0, 0, 0]);
        sticks.iter().for_each(|s| t.extend(s));
        t.extend([127, 4, 0, 0, 0, 0]);
        parse(&t)
    };
    let one = table(&[stick(1, 8192, 0x0D, 0x1A), stick(2, 0, 0x0D, 0x02)]);
    let two = table(&[stick(1, 4096, 0x0D, 0x1A), stick(2, 4096, 0x0D, 0x1A)]);
    let glued = table(&[stick(1, 4096, 0x0B, 0x1E), stick(2, 4096, 0x0B, 0x1E)]);
    one == Slots { sticks: vec![8192], kind: "DDR4", speed: 3200, free: 1, small: true, soldered: false }
        && advise(Some(&one)) == "Le vrai remède : une barrette de 8 Go de plus (DDR4, format portable). Windows voit un emplacement libre."
        && two.free == 0
        && advise(Some(&two)) == "Le vrai remède : passer à 16 Go en changeant les barrettes (DDR4, format portable)."
        && glued.soldered
        && glued.free == 0
        && advise(None) == mot("Le vrai remède : passer à 16 Go.", "The real cure: go up to 16 GB.")
}
