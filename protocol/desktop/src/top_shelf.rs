//! Apple TV's Top Shelf: the row above Nightjar's icon on the Home screen shows the games played on
//! each PC, newest first, as Android TV's channels do (one per PC). Nightjar writes `shelf.json` and
//! copies of the covers into the App Group its Top Shelf extension (`desktop/tvos/TopShelf.m`) reads,
//! when it goes to the background and after a stream starts. A card opens a [`play_link`], which
//! starts the game the way `--host … --app …` does.

use std::path::Path;

use crate::config::Recent;

/// The scheme of the links the Top Shelf opens. Pairing and invite links keep `rubylight:`.
pub const SCHEME: &str = "nightjar";
/// Games a PC's section shows.
const PER_PC: usize = 12;

#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Shelf {
    pub sections: Vec<Section>,
}

/// One PC's row.
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
}

/// One game's card: its cover's file in the App Group (empty without one) and the link it opens.
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Item {
    pub title: String,
    pub image: String,
    pub url: String,
}

/// The shelf for `recents` (newest first, as Home keeps them): a section per PC, in the order its
/// newest game was played and named by `pc_name` (a PC no longer saved is left out), with up to
/// [`PER_PC`] games. `cover` gives the file a game's cover was copied to, if it has one.
pub fn shelf(
    recents: &[Recent],
    pc_name: impl Fn(&str) -> Option<String>,
    mut cover: impl FnMut(&Recent) -> Option<String>,
) -> Shelf {
    let mut sections: Vec<(String, Section)> = Vec::new();
    for recent in recents {
        let index = match sections.iter().position(|(host, _)| *host == recent.host) {
            Some(index) => index,
            None => {
                let Some(title) = pc_name(&recent.host) else { continue };
                sections.push((recent.host.clone(), Section { title, items: Vec::new() }));
                sections.len() - 1
            }
        };
        let section = &mut sections[index].1;
        if section.items.len() < PER_PC {
            section.items.push(Item {
                title: recent.title.clone(),
                image: cover(recent).unwrap_or_default(),
                url: play_link(&recent.host, &recent.title),
            });
        }
    }
    Shelf { sections: sections.into_iter().map(|(_, section)| section).collect() }
}

/// The link a card opens: the PC by its unique id, the game by its name, as `--host` and `--app`
/// take them.
pub fn play_link(host: &str, app: &str) -> String {
    format!("{SCHEME}://play?host={}&app={}", encode(host), encode(app))
}

/// Whether a URL the system opened Nightjar with is a [`play_link`], in any case of the scheme.
pub fn is_play_link(url: &str) -> bool {
    url.get(..SCHEME.len() + 1)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case(&format!("{SCHEME}:")))
}

/// The PC and game of a [`play_link`]; None for any other link or one without both.
pub fn parse_play_link(url: &str) -> Option<(String, String)> {
    if !is_play_link(url) {
        return None;
    }
    let rest = &url[SCHEME.len() + 1..];
    let query = rest.strip_prefix("//play?")?;
    let (mut host, mut app) = (None, None);
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        let value = decode(value)?;
        match key {
            "host" => host = Some(value),
            "app" => app = Some(value),
            _ => {}
        }
    }
    Some((host.filter(|h| !h.is_empty())?, app.filter(|a| !a.is_empty())?))
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A launch's reason, written lower case for a log line, as a sentence for a toast.
pub fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The extension a cover's bytes call for, so the Home screen reads it by its name: the art cache
/// keeps every cover as `.img`.
pub fn image_extension(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG") {
        Some("png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// The newest cached cover of `app_id` in a PC's art folder (`<app>.img` or `<app>-<version>.img`).
pub fn newest_cover(art_dir: &Path, app_id: u32) -> Option<std::path::PathBuf> {
    let plain = format!("{app_id}.img");
    let versioned = format!("{app_id}-");
    std::fs::read_dir(art_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name == plain || (name.starts_with(&versioned) && name.ends_with(".img"))
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// Writes the shelf for this device's recent games to the App Group and tells tvOS it changed.
#[cfg(target_os = "tvos")]
pub fn publish(store: &crate::config::Store, recents: &[Recent], hosts: &crate::hosts::Hosts) {
    use nightjar_desktop_media::ios_bridge;
    let Some(dir) = ios_bridge::top_shelf_dir() else { return };
    let names: std::collections::HashMap<&str, String> = hosts
        .list
        .iter()
        .map(|h| {
            let alias = h.record.alias.as_deref().filter(|a| !a.is_empty());
            (h.record.unique_id.as_str(), alias.unwrap_or(&h.record.name).to_owned())
        })
        .collect();
    let mut kept = std::collections::HashSet::new();
    let shelf = shelf(
        recents,
        |host| names.get(host).cloned(),
        |recent| {
            let art = store.art_path(&recent.host, recent.app_id as i32, "");
            let source = newest_cover(art.parent()?, recent.app_id)?;
            let bytes = std::fs::read(&source).ok()?;
            let host: String = recent.host.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            let name = format!("{host}-{}.{}", recent.app_id, image_extension(&bytes)?);
            if std::fs::read(dir.join(&name)).ok().as_deref() != Some(&bytes[..]) {
                std::fs::write(dir.join(&name), &bytes).ok()?;
            }
            kept.insert(name.clone());
            Some(name)
        },
    );
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != "shelf.json" && !kept.contains(&name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let Ok(json) = serde_json::to_vec(&shelf) else { return };
    let temp = dir.join("shelf.json.tmp");
    if std::fs::write(&temp, json).and_then(|()| std::fs::rename(&temp, dir.join("shelf.json"))).is_ok() {
        ios_bridge::top_shelf_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recent(host: &str, app_id: u32, title: &str) -> Recent {
        Recent { host: host.into(), install_id: String::new(), app_id, title: title.into(), at: 0 }
    }

    #[test]
    fn a_section_per_pc_in_the_order_its_newest_game_was_played() {
        let recents = [recent("pc-a", 1, "Hades"), recent("pc-b", 7, "Wolf UI"), recent("pc-a", 2, "Celeste"), recent("gone", 3, "Lost")];
        let name = |host: &str| match host {
            "pc-a" => Some("Desk".to_owned()),
            "pc-b" => Some("Wolf".to_owned()),
            _ => None,
        };
        let shelf = shelf(&recents, name, |r| (r.app_id == 1).then(|| "a-1.png".to_owned()));
        assert_eq!(shelf.sections.len(), 2, "a PC no longer saved is left out");
        assert_eq!(shelf.sections[0].title, "Desk");
        let games: Vec<_> = shelf.sections[0].items.iter().map(|i| (i.title.as_str(), i.image.as_str())).collect();
        assert_eq!(games, [("Hades", "a-1.png"), ("Celeste", "")]);
        assert_eq!(shelf.sections[1].items[0].url, "nightjar://play?host=pc-b&app=Wolf%20UI");
    }

    #[test]
    fn a_section_holds_at_most_a_dozen_games() {
        let recents: Vec<_> = (0..20).map(|i| recent("pc", i, &format!("Game {i}"))).collect();
        let shelf = shelf(&recents, |_| Some("PC".into()), |_| None);
        assert_eq!(shelf.sections[0].items.len(), PER_PC);
        assert_eq!(shelf.sections[0].items[0].title, "Game 0", "newest first");
    }

    #[test]
    fn a_play_link_comes_back_as_it_went() {
        let link = play_link("1F2E-ab", "Tom Clancy's Rainbow Six® Siege & co");
        assert_eq!(parse_play_link(&link), Some(("1F2E-ab".into(), "Tom Clancy's Rainbow Six® Siege & co".into())));
        assert_eq!(parse_play_link(&link.replacen("nightjar", "NightJar", 1)).map(|(h, _)| h), Some("1F2E-ab".into()));
    }

    #[test]
    fn other_links_are_no_play_links() {
        assert!(!is_play_link("rubylight://pair?x=1"));
        assert_eq!(parse_play_link("nightjar://pair?host=a&app=b"), None);
        assert_eq!(parse_play_link("nightjar://play?host=a"), None, "a link without its game");
        assert_eq!(parse_play_link("nightjar://play?host=&app=b"), None);
        assert_eq!(parse_play_link("nightjar://play?host=a&app=%ZZ"), None);
    }

    #[test]
    fn a_reason_becomes_a_sentence() {
        assert_eq!(sentence("the PC Wolf cannot be reached"), "The PC Wolf cannot be reached");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn covers_are_named_by_what_they_hold() {
        assert_eq!(image_extension(b"\x89PNG\r\n"), Some("png"));
        assert_eq!(image_extension(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(image_extension(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(image_extension(b"GIF89a"), None);
    }

    #[test]
    fn the_newest_cover_of_a_game_is_found_among_its_versions() {
        let dir = std::env::temp_dir().join(format!("nightjar-top-shelf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("7.img"), b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("7-v2.img"), b"new").unwrap();
        std::fs::write(dir.join("70.img"), b"other game").unwrap();
        assert_eq!(newest_cover(&dir, 7), Some(dir.join("7-v2.img")));
        assert_eq!(newest_cover(&dir, 8), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
