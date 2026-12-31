//! The tool's answers to `list` and `magnets` → entries of the catalog. Pure.
//!
//! One post of the site is one entry, whatever the site renames about it. Its
//! magnet is that of the game itself: the first current record of the post
//! (the contract: the site puts the game first, extras after it).

use std::collections::HashMap;

use serde::Deserialize;

use super::super::parse::{MAX_SIZE_CHARS, ParsedEntry, one_line, timestamp, title_of};
use super::super::repo::Prepared;
use super::super::title_clean;
use crate::core::{magnet, net};

const SCHEMA_VERSION: u32 = 1;
const MB: f64 = 1024.0 * 1024.0;
/// So many times the original, a packed size was given in the wrong unit: the
/// site has a game of "1.3 GB" that is "664 GB" packed.
const WRONG_UNIT: f64 = 100.0;

#[derive(Debug)]
pub struct Archive {
    /// Where the tool's record of changes stood.
    pub cursor: String,
    pub items: Vec<Prepared>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// It speaks a newer form than we know.
    Newer,
    /// Not the whole archive, or the two answers are not of the same moment:
    /// what the catalog has is better.
    Unfinished,
    Broken,
}

#[derive(Deserialize)]
struct Head {
    schema_version: u32,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    cursor: String,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
struct Post {
    post_id: u64,
    title: String,
    url: String,
    published_at: String,
    #[serde(default)]
    repack_size: Option<String>,
    repack_size_mb: Option<f64>,
    original_size_mb: Option<f64>,
    /// The room after the installation, the largest that is named (since 0.4.0).
    installed_size_mb: Option<f64>,
    /// `v1.2 + 2 DLCs`, as the post's text has it.
    version: Option<String>,
    cover_url: Option<String>,
    removed_at: Option<String>,
}

#[derive(Deserialize)]
struct Link {
    post_id: u64,
    infohash: String,
    is_current: bool,
    magnet: String,
}

/// Whether the tool gave an answer of the form we know.
pub fn is_answer(answer: &[u8]) -> bool {
    head(answer).is_ok()
}

pub fn read(list: &[u8], magnets: &[u8]) -> Result<Archive, Unreadable> {
    let (of_list, of_magnets) = (head(list)?, head(magnets)?);
    if !of_list.complete || !of_magnets.complete || of_list.cursor != of_magnets.cursor {
        return Err(Unreadable::Unfinished);
    }
    let mut games = games(items(magnets)?);
    let items: Vec<Prepared> = items::<Post>(list)?.into_iter().filter_map(|post| entry(post, &mut games)).collect();
    // An archive without a game is none: it would empty the catalog.
    if items.is_empty() { Err(Unreadable::Broken) } else { Ok(Archive { cursor: of_list.cursor, items }) }
}

fn head(answer: &[u8]) -> Result<Head, Unreadable> {
    let head: Head = serde_json::from_slice(answer).map_err(|_| Unreadable::Broken)?;
    if head.schema_version == SCHEMA_VERSION { Ok(head) } else { Err(Unreadable::Newer) }
}

fn items<T: for<'a> Deserialize<'a>>(answer: &[u8]) -> Result<Vec<T>, Unreadable> {
    let items: Items<T> = serde_json::from_slice(answer).map_err(|err| {
        tracing::warn!(error = %err, "an answer of the catalog's tool cannot be read");
        Unreadable::Broken
    })?;
    Ok(items.items)
}

/// The magnet of each post's game. A hash can have several links: the first
/// one we can use counts. That of another hash would be another download.
fn games(links: Vec<Link>) -> HashMap<u64, String> {
    let mut games: HashMap<u64, (String, Option<String>)> = HashMap::new();
    for link in links.into_iter().filter(|link| link.is_current) {
        let (hash, found) = games.entry(link.post_id).or_insert_with(|| (link.infohash.clone(), None));
        if found.is_none() && *hash == link.infohash {
            *found = magnet::parse_listed(within(&link.magnet)).ok();
        }
    }
    games.into_iter().filter_map(|(post, (_, found))| Some((post, found?))).collect()
}

/// Some links carry a hundred trackers, of which only a few are kept: a longer
/// one than we take is cut after its last whole part.
fn within(link: &str) -> &str {
    if link.len() <= magnet::MAX_MAGNET_BYTES {
        return link;
    }
    link.get(..magnet::MAX_MAGNET_BYTES).and_then(|head| head.get(..head.rfind('&')?)).unwrap_or(link)
}

/// The site's own words where the number, the least of what they name, says
/// less: "from 26 GB", "1.3/3.8 GB". Without its remarks in brackets.
fn size_text(text: &str) -> Option<String> {
    let text = one_line(text);
    let text = text.split(['[', '(', '{']).next().unwrap_or_default().trim();
    let plain = text.starts_with(|c: char| c.is_ascii_digit()) && !text.contains(['/', '~', '+']) && !text.contains(" or ");
    (!plain && !text.is_empty() && text.chars().count() <= MAX_SIZE_CHARS).then(|| text.to_owned())
}

fn bytes(mb: f64) -> Option<u64> {
    let bytes = mb * MB;
    (1.0..9.0e18).contains(&bytes).then(|| bytes.round() as u64)
}

fn entry(post: Post, games: &mut HashMap<u64, String>) -> Option<Prepared> {
    if post.removed_at.is_some() {
        return None;
    }
    let title = title_of(&post.title)?;
    let magnet = games.remove(&post.post_id);
    let page = net::parse_https_url(&post.url).ok().map(|url| url.to_string());
    if magnet.is_none() && page.is_none() {
        return None;
    }
    let size = post.repack_size_mb.map(|mb| if post.original_size_mb.is_some_and(|original| mb > original * WRONG_UNIT) { mb / 1024.0 } else { mb });
    let entry = ParsedEntry {
        title,
        file_size: post.repack_size_mb.and(post.repack_size.as_deref()).and_then(size_text),
        file_size_bytes: size.and_then(bytes),
        magnet,
        direct_uris: page.into_iter().collect(),
        upload_ts: timestamp(&post.published_at),
        upload_date: Some(one_line(&post.published_at)),
    };
    let cover = post.cover_url.as_deref().and_then(cover);
    let mut item = Prepared::new(entry, format!("post:{}", post.post_id), cover);
    // One of "4.5 MB" for a game of 2.4 GB packed: a slip of the site.
    item.installed_bytes = post.installed_size_mb.filter(|&mb| size.is_none_or(|packed| mb * 2.0 > packed)).and_then(bytes);
    if item.version_hint.is_none() {
        // Behind a `+` stands the version of something added. What the title
        // says too was judged there: `V2 Remastered` is part of a name.
        let field = post.version.as_deref().and_then(|text| text.split('+').next()).map(one_line);
        item.version_hint = field.filter(|field| !item.entry.title.contains(field.as_str())).as_deref().and_then(title_clean::version_hint);
    }
    Some(item)
}

/// Older posts still say `http:`; those servers answer to `https` as well.
fn cover(url: &str) -> Option<String> {
    let url = url.strip_prefix("http://").map_or_else(|| url.to_owned(), |rest| format!("https://{rest}"));
    net::parse_https_url(&url).ok().map(|url| url.to_string())
}

#[cfg(test)]
pub mod tests {
    use serde_json::{Value, json};

    use super::*;

    pub fn post(id: u64, title: &str) -> Value {
        json!({ "post_id": id, "title": title, "name": title, "version": null, "url": format!("https://games.example.com/{id}/"),
            "published_at": "2026-12-29T06:40:23Z", "modified_at": "2026-12-29T06:40:23Z", "repack_size": "from 3.5 GB", "repack_size_mb": 3584.0,
            "cover_url": "http://pictures.example.com/a.jpg", "removed_at": null, "hashes": [] })
    }

    pub fn link(post: u64, hash: char, rest: &str) -> Value {
        let infohash = hash.to_string().repeat(40);
        json!({ "post_id": post, "name": "x", "infohash": infohash, "is_current": true, "position": 3, "magnet": format!("magnet:?xt=urn:btih:{infohash}{rest}") })
    }

    pub fn answer(cursor: &str, items: &[Value]) -> Vec<u8> {
        json!({ "schema_version": 1, "cursor": cursor, "complete": true, "items": items }).to_string().into_bytes()
    }

    #[test]
    fn a_post_is_one_entry_with_its_page_size_and_cover() -> Result<(), Unreadable> {
        let list = answer("a:1", &[post(7, "Blood  West – v4.0.5 + 3 DLCs")]);
        let archive = read(&list, &answer("a:1", &[link(7, 'c', "&dn=Blood")]))?;
        assert_eq!((archive.cursor.as_str(), archive.items.len()), ("a:1", 1));
        let item = &archive.items[0];
        assert_eq!((item.item_key.as_str(), item.entry.title.as_str(), item.clean_title.as_str()), ("post:7", "Blood West – v4.0.5 + 3 DLCs", "Blood West"));
        assert_eq!((item.entry.file_size.as_deref(), item.entry.file_size_bytes), (Some("from 3.5 GB"), Some(3_758_096_384)));
        assert_eq!((item.entry.upload_ts, item.entry.direct_uris.as_slice()), (Some(1_798_526_423), ["https://games.example.com/7/".to_owned()].as_slice()));
        assert_eq!(item.cover_url.as_deref(), Some("https://pictures.example.com/a.jpg"));
        Ok(())
    }

    #[test]
    fn what_the_title_leaves_out_or_gets_wrong_is_taken_from_the_rest() -> Result<(), Unreadable> {
        let with = |id: u64, title: &str, more: &[(&str, Value)]| {
            let mut post = post(id, title);
            for (key, value) in more {
                post[*key] = value.clone();
            }
            post
        };
        let list = answer(
            "a:1",
            &[
                with(1, "EVERSPACE", &[("version", json!("v1.3.3.36382 + DLC"))]),
                with(2, "Some Game", &[("version", json!("+ DLC + Mod v0.2"))]),
                with(3, "Blood West, v4.4.1 + DLC", &[("version", json!("v4.4.1"))]),
                with(6, "Danganronpa V3: Killing Harmony", &[("version", json!("V3: Killing Harmony"))]),
                with(7, "Sniper Elite V2 Remastered", &[("version", json!("V2 Remastered"))]),
                with(8, "Demolish & Build 3", &[("version", json!("Build 3"))]),
                with(4, "Carpet", &[("repack_size", json!("664 GB")), ("repack_size_mb", json!(679_936.0)), ("original_size_mb", json!(1331.2)), ("installed_size_mb", json!(1500.0))]),
                with(5, "Grown", &[("repack_size", json!("5.7 GB")), ("repack_size_mb", json!(5836.8)), ("original_size_mb", json!(1536.0)), ("installed_size_mb", json!(4.5))]),
            ],
        );
        let archive = read(&list, &answer("a:1", &[link(3, 'c', "&dn=Blood+West%3A+Gold+Edition+%28v5.0.3+%2B+3+DLCs%29"), link(8, 'd', "&dn=Demolish+%26amp%3B+Build+3+%28MULTi9%29")]))?;
        let versions: Vec<_> = archive.items.iter().take(6).map(|item| item.version_hint.as_deref()).collect();
        assert_eq!(versions, [Some("v1.3.3.36382"), None, Some("v5.0.3"), None, None, None]);
        let sizes: Vec<_> = archive.items.iter().skip(6).map(|item| item.entry.file_size_bytes).collect();
        assert_eq!(sizes, [Some(664 * 1_048_576), Some(6_120_328_397)]);
        let installed: Vec<_> = archive.items.iter().map(|item| item.installed_bytes).skip(5).collect();
        assert_eq!(installed, [None, Some(1500 * 1_048_576), None], "not told, told, and less than its own download");
        Ok(())
    }

    #[test]
    fn a_size_that_is_not_one_number_keeps_the_sites_words() {
        for (text, shown) in [("from 26 GB [Selective Download]", "from 26 GB"), ("828 MB/1 MB", "828 MB/1 MB"), ("6.2 or 13.1 GB (two versions)", "6.2 or 13.1 GB"), ("8.8~9.5 GB", "8.8~9.5 GB")] {
            assert_eq!(size_text(text).as_deref(), Some(shown));
        }
        for text in ["3.4 GB", "950 MB [!]", "", "[Selective Download]", &format!("from {} GB", "1".repeat(60))] {
            assert_eq!(size_text(text), None, "{text}");
        }
    }

    /// Geometry Wars 3 has 92 trackers.
    #[test]
    fn a_link_with_too_many_trackers_is_still_the_game() -> Result<(), Unreadable> {
        let trackers: String = (0..120).map(|i| format!("&tr=udp%3A%2F%2Ftracker{i}.example.com%3A1337%2Fannounce")).collect();
        let archive = read(&answer("a:1", &[post(1, "One")]), &answer("a:1", &[link(1, 'c', &format!("&dn=One{trackers}"))]))?;
        let magnet = archive.items[0].entry.magnet.clone().unwrap_or_default();
        assert!(magnet.starts_with(&format!("magnet:?xt=urn:btih:{}", "c".repeat(40))) && magnet.contains("tracker0."), "{magnet}");
        Ok(())
    }

    /// Blood West has a texture pack and an older build beside the game.
    #[test]
    fn the_first_current_torrent_is_the_game() -> Result<(), Unreadable> {
        let hash = |archive: &Archive, at: usize| archive.items[at].entry.magnet.as_deref().and_then(|m| m.chars().nth(20));
        let list = answer("a:1", &[post(1, "One"), post(2, "Two"), post(3, "Three"), post(4, "Four")]);
        let mut old = link(3, 'a', "");
        old["is_current"] = json!(false);
        // The same torrent, but a link nobody can use.
        let broken = |post, hash| {
            let mut link = link(post, hash, "");
            link["magnet"] = json!("magnet:?xt=urn:btih:short");
            link
        };
        let magnets = answer(
            "a:1",
            &[link(1, 'c', ""), link(1, 'a', ""), broken(2, 'd'), link(2, 'd', "&dn=short"), link(2, 'b', ""), old, broken(4, 'e'), link(4, 'b', "")],
        );
        let archive = read(&list, &magnets)?;
        assert_eq!(hash(&archive, 0), Some('c'), "not the lowest hash");
        assert_eq!(hash(&archive, 1), Some('d'), "the next link of the same torrent");
        assert_eq!(hash(&archive, 2), None, "one that has left the site is not offered");
        assert_eq!(hash(&archive, 3), None, "rather its page than another torrent");
        assert_eq!(archive.items[3].entry.direct_uris.len(), 1);
        Ok(())
    }

    #[test]
    fn only_a_whole_archive_of_one_moment_counts() {
        let (list, magnets) = (answer("a:1", &[post(1, "One")]), answer("a:1", &[link(1, 'c', "")]));
        assert!(read(&list, &magnets).is_ok());
        let with = |bytes: &[u8], from: &str, to: &str| String::from_utf8_lossy(bytes).replace(from, to).into_bytes();
        assert_eq!(read(&with(&list, "\"complete\":true", "\"complete\":false"), &magnets).err(), Some(Unreadable::Unfinished));
        assert_eq!(read(&list, &with(&magnets, "\"complete\":true", "\"complete\":false")).err(), Some(Unreadable::Unfinished));
        assert_eq!(read(&list, &with(&magnets, "a:1", "a:2")).err(), Some(Unreadable::Unfinished));
        assert_eq!(read(&with(&list, "\"schema_version\":1", "\"schema_version\":2"), &magnets).err(), Some(Unreadable::Newer));
        assert_eq!(read(b"{}", &magnets).err(), Some(Unreadable::Broken));
        assert_eq!(read(&with(&list, "post_id", "id"), &magnets).err(), Some(Unreadable::Broken));
        let mut gone = post(1, "One");
        gone["removed_at"] = json!("2026-12-30T00:00:00Z");
        assert_eq!(read(&answer("a:1", &[gone]), &magnets).err(), Some(Unreadable::Broken), "nothing is left of it");
    }
}
