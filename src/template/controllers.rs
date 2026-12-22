//! The controllers database: arcade sticks and leverless controllers by vendor, published
//! by the official templates repository next to its index (`controllers.json`). The
//! Template properties panel suggests its vendors and models while they are typed.
//!
//! The file (format 1), of which only the names are read:
//!
//! ```json
//! {"format": 1, "generated": "2026-12-01", "vendors": [{
//!     "id": "hori", "name": "Hori", "aliases": ["..."],
//!     "models": [{"id": "hori-fighting-edge", "name": "Fighting Edge", "...": "..."}]
//! }]}
//! ```
//!
//! Like the indexes, it is saved when it loads, and the copy saved stands in for it while
//! it can't be read (see `render::effects::repository::get_list`). It loads once per
//! session, in the background, when the template manager opens or a template is edited.

use std::sync::Arc;
use std::thread::JoinHandle;

use serde::Deserialize;

use crate::render::effects::repository::{get_list, readable, template_scheme};

/// The format of the file this app reads.
const FORMAT: u32 = 1;
/// Longest file read.
const MAX_FILE: u64 = 4 << 20;
/// Most suggestions offered at once.
const MAX_SUGGESTIONS: usize = 8;
/// The vendor holding the models whose maker isn't known yet: never suggested as a
/// vendor.
const UNKNOWN_VENDOR: &str = "independent";

/// The address of the official database: `controllers.json` next to the official
/// templates index.
pub fn url() -> String {
    let index = super::repository::OFFICIAL;
    let dir = index.rsplit_once('/').map_or(index, |(dir, _)| dir);
    format!("{dir}/controllers.json")
}

/// The database.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Database {
    #[serde(deserialize_with = "readable")]
    pub vendors: Vec<Vendor>,
}

/// A vendor and its models.
#[derive(Clone, Debug, Deserialize)]
pub struct Vendor {
    pub id: String,
    pub name: String,
    /// Other names or brands it sells under.
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(deserialize_with = "readable")]
    pub models: Vec<Model>,
}

/// A controller model.
#[derive(Clone, Debug, Deserialize)]
pub struct Model {
    pub name: String,
}

/// Reads the database from `text`: vendors and models that can't be read are left out.
pub fn parse(text: &str) -> Result<Database, String> {
    #[derive(Deserialize)]
    struct Head {
        format: u32,
    }
    let head: Head = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if head.format != FORMAT {
        return Err(format!("format {} is not {FORMAT}", head.format));
    }
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// The official database, downloaded, else the copy saved when it last loaded.
pub fn fetch_or_saved() -> Result<Database, String> {
    get_list(&url(), MAX_FILE, template_scheme, parse).map(|(db, _)| db)
}

/// `text` trimmed, in lowercase, to compare.
fn key(text: &str) -> String {
    text.trim().to_lowercase()
}

/// The `names` matching `query` (ignoring case): those starting with it first, then
/// those holding it, each once, at most [MAX_SUGGESTIONS]. None for an empty query, nor
/// when the only one is the query itself.
fn rank<'a>(names: impl Iterator<Item = &'a str>, query: &str) -> Vec<&'a str> {
    let query = key(query);
    if query.is_empty() {
        return Vec::new();
    }
    let mut starting = Vec::new();
    let mut holding = Vec::new();
    for name in names {
        let lower = name.to_lowercase();
        if (starting.iter().chain(&holding)).any(|n: &&str| n.to_lowercase() == lower) {
            continue;
        }
        if lower.starts_with(&query) {
            starting.push(name);
        } else if lower.contains(&query) {
            holding.push(name);
        }
    }
    starting.append(&mut holding);
    starting.truncate(MAX_SUGGESTIONS);
    if let [only] = starting[..]
        && key(only) == query
    {
        starting.clear();
    }
    starting
}

/// `names` in alphabetical order, ignoring case, each once.
fn sorted<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut names: Vec<&str> = names.collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup_by_key(|n| n.to_lowercase());
    names
}

impl Database {
    /// The vendor named `name`, or sold under it, ignoring case.
    fn vendor(&self, name: &str) -> Option<&Vendor> {
        let name = key(name);
        (!name.is_empty())
            .then(|| {
                self.vendors
                    .iter()
                    .find(|v| key(&v.name) == name || v.aliases.iter().any(|a| key(a) == name))
            })
            .flatten()
    }

    /// The vendors to suggest for `query`: their names, those holding it first (see
    /// [rank]), then those sold under a name holding it.
    pub fn vendors(&self, query: &str) -> Vec<&str> {
        let q = key(query);
        let known = (self.vendors.iter()).filter(|v| v.id != UNKNOWN_VENDOR);
        let mut found = rank(known.clone().map(|v| v.name.as_str()), query);
        if q.is_empty() {
            return found;
        }
        for v in known {
            if found.len() < MAX_SUGGESTIONS
                && key(&v.name) != q
                && !found.contains(&v.name.as_str())
                && v.aliases.iter().any(|a| key(a).contains(&q))
            {
                found.push(&v.name);
            }
        }
        found
    }

    /// Every vendor, for the whole list: their names in alphabetical order, but the one
    /// holding the models whose maker isn't known.
    pub fn all_vendors(&self) -> Vec<&str> {
        let known = (self.vendors.iter()).filter(|v| v.id != UNKNOWN_VENDOR);
        sorted(known.map(|v| v.name.as_str()))
    }

    /// The models for the whole list, in alphabetical order: those of `vendor` when it
    /// names one of the database (or one of its aliases), else those of every vendor.
    pub fn all_models(&self, vendor: &str) -> Vec<&str> {
        match self.vendor(vendor) {
            Some(v) => sorted(v.models.iter().map(|m| m.name.as_str())),
            None => sorted(
                (self.vendors.iter())
                    .flat_map(|v| &v.models)
                    .map(|m| m.name.as_str()),
            ),
        }
    }

    /// The models to suggest for `query`: those of `vendor` when it names one of the
    /// database (or one of its aliases), else those of every vendor.
    pub fn models(&self, vendor: &str, query: &str) -> Vec<&str> {
        match self.vendor(vendor) {
            Some(v) => rank(v.models.iter().map(|m| m.name.as_str()), query),
            None => rank(
                (self.vendors.iter())
                    .flat_map(|v| &v.models)
                    .map(|m| m.name.as_str()),
                query,
            ),
        }
    }
}

/// The database as it loads, once per session.
#[derive(Default)]
pub enum Loader {
    /// Not asked for yet.
    #[default]
    Idle,
    Loading(JoinHandle<Result<Database, String>>),
    Ready(Arc<Database>),
    /// It couldn't be read (logged): no suggestions this session.
    Failed,
}

impl Loader {
    /// Starts loading it in the background, unless it was already; `ctx` is repainted
    /// when it is done.
    pub fn start(&mut self, ctx: &egui::Context) {
        if matches!(self, Loader::Idle) {
            let ctx = ctx.clone();
            *self = Loader::Loading(std::thread::spawn(move || {
                let db = fetch_or_saved();
                ctx.request_repaint();
                db
            }));
        }
    }

    /// The database once loaded.
    pub fn get(&mut self) -> Option<Arc<Database>> {
        if let Loader::Loading(handle) = self
            && handle.is_finished()
        {
            let Loader::Loading(handle) = std::mem::take(self) else {
                unreachable!()
            };
            *self = match handle.join() {
                Ok(Ok(db)) => Loader::Ready(Arc::new(db)),
                Ok(Err(e)) => {
                    log::warn!("controllers database: {e}");
                    Loader::Failed
                }
                Err(_) => Loader::Failed,
            };
        }
        match self {
            Loader::Ready(db) => Some(db.clone()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Database {
        parse(
            r#"{"format": 1, "generated": "2026-12-01", "vendors": [
                {"id": "hori", "name": "Hori", "country": "JP", "models": [
                    {"id": "hori-fighting-edge", "name": "Fighting Edge", "type": "arcade_stick"},
                    {"id": "hori-fighting-stick-alpha", "name": "Fighting Stick Alpha"},
                    {"id": "hori-real-arcade-pro", "name": "Real Arcade Pro"},
                    {"id": "broken", "name": 3}
                ]},
                {"id": "sony", "name": "Sony Interactive Entertainment",
                 "aliases": ["PlayStation"], "models": [
                    {"id": "sony-flex", "name": "Flex Stick"}
                ]},
                {"id": "independent", "name": "Independent / maker not yet attributed", "models": [
                    {"id": "independent-snack-box", "name": "Snack Box Micro"}
                ]},
                {"id": "no-models", "name": 5}
            ]}"#,
        )
        .unwrap()
    }

    #[test]
    fn unreadable_vendors_and_models_are_left_out() {
        let db = db();
        assert_eq!(db.vendors.len(), 3);
        assert_eq!(db.vendors[0].models.len(), 3);
    }

    #[test]
    fn another_format_is_refused() {
        assert!(parse(r#"{"format": 2, "vendors": []}"#).is_err());
        assert!(parse("not json").is_err());
    }

    #[test]
    fn the_address_is_next_to_the_official_index() {
        assert_eq!(
            url(),
            "https://bzhmaddog.github.io/artwork-creator-templates/controllers.json"
        );
    }

    #[test]
    fn vendors_are_found_by_name_or_alias_but_not_the_unknown_one() {
        let db = db();
        assert_eq!(db.vendors("ho"), ["Hori"]);
        assert_eq!(db.vendors("station"), ["Sony Interactive Entertainment"]);
        assert!(db.vendors("independent").is_empty());
        assert!(db.vendors("").is_empty());
        // Typed in full: nothing left to suggest.
        assert!(db.vendors("hori").is_empty());
    }

    #[test]
    fn models_start_with_the_query_first() {
        let db = db();
        assert_eq!(
            db.models("", "fi"),
            ["Fighting Edge", "Fighting Stick Alpha"]
        );
        assert_eq!(
            db.models("", "stick"),
            ["Fighting Stick Alpha", "Flex Stick"]
        );
        assert_eq!(db.models("", "arcade"), ["Real Arcade Pro"]);
        // Every vendor's, the unknown one's too.
        assert_eq!(db.models("", "snack"), ["Snack Box Micro"]);
    }

    #[test]
    fn the_whole_lists_are_in_alphabetical_order() {
        let db = db();
        assert_eq!(db.all_vendors(), ["Hori", "Sony Interactive Entertainment"]);
        assert_eq!(db.all_models("playstation"), ["Flex Stick"]);
        assert_eq!(
            db.all_models("Hori"),
            ["Fighting Edge", "Fighting Stick Alpha", "Real Arcade Pro"]
        );
        // A vendor it doesn't know, or none: every model.
        assert_eq!(db.all_models("Acme").len(), 5);
        assert_eq!(db.all_models("")[4], "Snack Box Micro");
    }

    #[test]
    fn models_are_those_of_the_vendor_typed() {
        let db = db();
        assert_eq!(db.models("hori", "stick"), ["Fighting Stick Alpha"]);
        assert_eq!(db.models(" PlayStation ", "stick"), ["Flex Stick"]);
        // A vendor the database doesn't know: every model.
        assert_eq!(
            db.models("Cosmox", "stick"),
            ["Fighting Stick Alpha", "Flex Stick"]
        );
    }

    #[test]
    fn a_name_matching_twice_is_suggested_once() {
        let names = ["T16", "t16", "T16 Pro"];
        assert_eq!(rank(names.into_iter(), "t1"), ["T16", "T16 Pro"]);
    }
}
