//! Mises à jour des applis, avec winget, l'outil de Microsoft livré avec Windows. L'appli ne
//! télécharge rien elle-même : winget vérifie chaque fichier avant de l'ouvrir.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upgrade {
    pub name: String,
    id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Installée, mais finie seulement au redémarrage.
    Reboot,
    Failed,
}

fn tool() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?).join("Microsoft\\WindowsApps\\winget.exe");
    // Un raccourci du Store : il existe, sans être un fichier ordinaire.
    p.symlink_metadata().is_ok().then_some(p)
}

/// Lance winget sans fenêtre. Rend son code et ce qu'il a écrit. Rien : absent, ou trop long.
fn run(args: &[&str], limit: Duration) -> Option<(u32, String)> {
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut c = Command::new(tool()?);
    c.args(args).args(["--source", "winget", "--accept-source-agreements", "--disable-interactivity"]);
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_WINDOW).spawn().ok()?;
    let mut out = p.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = std::io::Read::read_to_end(&mut out, &mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let start = Instant::now();
    let code = loop {
        match p.try_wait() {
            Ok(Some(s)) => break s.code()? as u32,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(200)),
            _ => {
                let _ = p.kill();
                return None;
            }
        }
    };
    Some((code, reader.join().ok()?))
}

/// Celles-là se tiennent à jour toutes seules, et la dernière est winget lui-même.
const OWN: &[&str] = &["Microsoft.Edge", "Microsoft.EdgeWebView2Runtime", "Microsoft.AppInstaller"];

/// Bases de données et outils de développeur : une nouvelle version peut casser ce qui s'en
/// sert. Proposés, mais pas cochés d'avance.
const CAREFUL: &[&str] = &["mongodb", "postgresql", "mysql", "mariadb", "sqlserver", "openssl", "llvm", "python", "nodejs", "jdk", "docker", "visualstudio", "golang", "rubyinstaller", "virtualbox", "vmware"];

impl Upgrade {
    /// À cocher d'avance ?
    pub fn safe(&self) -> bool {
        let id = self.id.to_lowercase();
        !CAREFUL.iter().any(|c| id.contains(c))
    }
}

/// Applis qui ont une version plus récente. Rien : winget est absent ou n'a pas répondu.
pub fn upgrades() -> Option<Vec<Upgrade>> {
    /// Aucune mise à jour : winget le dit par ce code.
    const NOTHING: u32 = 0x8A15_002B;
    let (code, text) = run(&["upgrade"], Duration::from_secs(60))?;
    (code == 0 || code == NOTHING).then(|| parse(&text).into_iter().filter(|u| !OWN.contains(&u.id.as_str())).collect())
}

/// Lit le tableau de winget. Ses titres changent avec la langue, pas leur ordre : nom,
/// identifiant, version, version proposée.
fn parse(text: &str) -> Vec<Upgrade> {
    // Une barre d'avancement est réécrite sur place : seul son dernier état compte.
    let lines: Vec<Vec<char>> = text.lines().map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or("").trim_end().chars().collect()).collect();
    let ruler = |l: &Vec<char>| l.len() > 20 && l.iter().all(|c| *c == '-');
    let Some(i) = lines.iter().position(ruler) else { return vec![] };
    let Some(head) = i.checked_sub(1).map(|i| &lines[i]) else { return vec![] };
    // Début de chaque colonne.
    let at: Vec<usize> = (0..head.len()).filter(|j| head[*j] != ' ' && (*j == 0 || head[*j - 1] == ' ')).collect();
    if at.len() < 4 {
        return vec![];
    }
    let mut out: Vec<Upgrade> = vec![];
    for l in &lines[i + 1..] {
        // Le tableau finit à la première ligne qui n'en a pas la forme : le total, ou une note.
        if l.len() <= at[3] || l[at[1] - 1] != ' ' || l[at[2] - 1] != ' ' {
            break;
        }
        let cell = |a: usize, b: usize| l[a..b].iter().collect::<String>().trim().to_string();
        let (name, id) = (cell(at[0], at[1]), cell(at[1], at[2]));
        if name.is_empty() || id.is_empty() || id.contains(' ') {
            break;
        }
        out.push(Upgrade { name: name.trim_end_matches('…').to_string(), id });
    }
    out
}

/// Met une appli à jour, sans fenêtre ni question.
pub fn upgrade(u: &Upgrade) -> Outcome {
    const FINISH_AT_REBOOT: u32 = 0x8A15_0109;
    // Un identifiant trop long est coupé dans le tableau : son début suffit à le retrouver.
    let (id, whole) = u.id.strip_suffix('…').map_or((u.id.as_str(), true), |s| (s, false));
    let mut args = vec!["upgrade", "--id", id, "--silent", "--accept-package-agreements"];
    if whole {
        args.push("--exact");
    }
    let code = run(&args, Duration::from_secs(900)).map(|r| r.0);
    crate::config::log(&format!("  {} : {}", u.name, code.map_or("winget n'a pas fini".into(), |c| format!("winget {c:#x}"))));
    match code {
        Some(0) => Outcome::Done,
        Some(FINISH_AT_REBOOT) => Outcome::Reboot,
        _ => Outcome::Failed,
    }
}

pub fn self_check() -> bool {
    let fr = "\r   - \r   \\ \r                    \rNom                        ID                   Version    Disponible Source\r\n---------------------------------------------------------------------------------\r\nMozilla Firefox (x64 fr)   Mozilla.Firefox      145.0      146.0.1    winget\r\nVLC media player           VideoLAN.VLC         3.0.20     3.0.21     winget\r\nUn nom vraiment très long… Editeur.Identifiant… 1.0        2.0        winget\r\n3 mises à niveau disponibles.\r\n";
    let l = parse(fr);
    l.len() == 3
        && l[0] == Upgrade { name: "Mozilla Firefox (x64 fr)".into(), id: "Mozilla.Firefox".into() }
        && l[1].id == "VideoLAN.VLC"
        && l[2] == Upgrade { name: "Un nom vraiment très long".into(), id: "Editeur.Identifiant…".into() }
        && parse("Aucun package installé ne correspond aux critères de saisie.").is_empty()
        && parse("").is_empty()
        && l[0].safe()
        && !Upgrade { name: String::new(), id: "MongoDB.Server".into() }.safe()
}

/// Ce que winget répond, tel quel. Pour l'essai sur un vrai Windows.
pub fn trial() -> String {
    format!("outil {:?}\n{:?}\nlu : {:?}", tool(), run(&["upgrade"], Duration::from_secs(120)), upgrades())
}

#[cfg(feature = "demo")]
pub fn examples() -> Vec<Upgrade> {
    ["Mozilla Firefox (x64 fr)", "VLC media player", "Discord", "Notepad++", "7-Zip 24.09 (x64)", "OBS Studio", "Blender", "CapCut", "Git", "GitHub CLI", "Notion", "Medal", "Audacity", "GIMP", "Python 3.13", "Microsoft Visual C++ v14 Redistributable (x64) - 14.52.37025, avec un nom vraiment trop long pour la ligne"].map(|n| Upgrade { name: n.into(), id: n.into() }).to_vec()
}
