//! Deduplicating and merging search results returned across multiple providers and ID systems.
//!
//! Search asks every installed searchable catalog at once. Two providers often return the same title
//! under different identifier systems (for example IMDb `tt0133093`, TMDB `tmdb:603`, TVDB
//! `tvdb:81189`, Kitsu `kitsu:199`, or a provider-local opaque id). Results are kept in provider
//! priority order; duplicates merge into the first match, enriching any missing metadata and
//! recording the alternate IDs.

use crate::SearchGroup;
use nimbus_domain::{MediaId, MediaSummary, MediaType, OPAQUE_NAMESPACE};
use std::collections::{HashMap, HashSet};

struct Kept {
    group_idx: usize,
    item_idx: usize,
    media_type: MediaType,
    all_ids: HashSet<MediaId>,
    /// Non-opaque namespaces already claimed by this result (two different IDs in the same
    /// non-opaque namespace represent genuinely different titles, not cross-ID duplicates).
    namespaces: HashSet<String>,
    /// Providers that contributed an opaque ID to this result (two different opaque IDs from
    /// the same provider are distinct entries in that provider).
    opaque_providers: HashSet<String>,
    year: Option<u16>,
}

/// Remove duplicate titles across search groups (both exact ID matches and cross-ID matches),
/// merging missing metadata into the first matching result and dropping groups left empty.
pub(crate) fn dedup_search_groups(groups: &mut Vec<SearchGroup>) {
    // Pre-scan years seen for each (media_type, normalized_title) so a result with no release year
    // won't blindly merge into the wrong remake (e.g. Dune 1984 vs Dune 2021).
    let mut years_by_title: HashMap<(MediaType, String), HashSet<u16>> = HashMap::new();
    for g in groups.iter() {
        for item in &g.items {
            let (norm, year) = title_and_year(item);
            if !norm.is_empty()
                && let Some(y) = year
            {
                years_by_title.entry((item.media_type, norm)).or_default().insert(y);
            }
        }
    }

    let mut kept: Vec<Kept> = Vec::new();
    // Fast lookup for exact and alternate ID matches.
    let mut id_index: HashMap<(MediaType, MediaId), usize> = HashMap::new();
    // Candidate indices sharing (media_type, normalized_title).
    let mut title_index: HashMap<(MediaType, String), Vec<usize>> = HashMap::new();

    for group_idx in 0..groups.len() {
        let items = std::mem::take(&mut groups[group_idx].items);
        let mut retained = Vec::with_capacity(items.len());

        for item in items {
            let (norm_title, year) = title_and_year(&item);
            let item_ids: Vec<MediaId> = std::iter::once(item.id.clone()).chain(item.alternate_ids.iter().cloned()).collect();

            // 1. Exact ID or explicit cross-ID match (same media_type).
            let mut match_idx = item_ids.iter().find_map(|id| id_index.get(&(item.media_type, id.clone())).copied());

            // 2. Cross-ID match by normalized title + compatible year across different ID systems.
            if match_idx.is_none() && !norm_title.is_empty() {
                let ambiguous_year = years_by_title.get(&(item.media_type, norm_title.clone())).is_some_and(|ys| ys.len() > 1);
                if let Some(candidates) = title_index.get(&(item.media_type, norm_title.clone())) {
                    match_idx =
                        candidates.iter().copied().find(|&idx| can_merge_cross_id(&kept[idx], &item, &item_ids, year, ambiguous_year));
                }
            }

            if let Some(idx) = match_idx {
                let target_group = kept[idx].group_idx;
                let target_item = kept[idx].item_idx;
                let winner =
                    if target_group == group_idx { &mut retained[target_item] } else { &mut groups[target_group].items[target_item] };
                merge_into(winner, &item);
                let entry = &mut kept[idx];
                if entry.year.is_none() && year.is_some() {
                    entry.year = year;
                }
                for id in item_ids {
                    record_id(entry, &mut id_index, idx, id, &item.provider_id);
                }
                if !norm_title.is_empty() {
                    let list = title_index.entry((item.media_type, norm_title)).or_default();
                    if !list.contains(&idx) {
                        list.push(idx);
                    }
                }
            } else {
                let item_idx = retained.len();
                let kept_idx = kept.len();
                let mut entry = Kept {
                    group_idx,
                    item_idx,
                    media_type: item.media_type,
                    all_ids: HashSet::new(),
                    namespaces: HashSet::new(),
                    opaque_providers: HashSet::new(),
                    year,
                };
                for id in item_ids {
                    record_id(&mut entry, &mut id_index, kept_idx, id, &item.provider_id);
                }
                if !norm_title.is_empty() {
                    title_index.entry((item.media_type, norm_title)).or_default().push(kept_idx);
                }
                kept.push(entry);
                retained.push(item);
            }
        }

        groups[group_idx].items = retained;
    }

    groups.retain(|g| !g.items.is_empty() || g.error.is_some());
}

fn record_id(entry: &mut Kept, id_index: &mut HashMap<(MediaType, MediaId), usize>, kept_idx: usize, id: MediaId, provider_id: &str) {
    if id.namespace() == OPAQUE_NAMESPACE {
        if !provider_id.is_empty() {
            entry.opaque_providers.insert(provider_id.to_owned());
        }
    } else {
        entry.namespaces.insert(id.namespace().to_owned());
    }
    id_index.entry((entry.media_type, id.clone())).or_insert(kept_idx);
    entry.all_ids.insert(id);
}

fn can_merge_cross_id(existing: &Kept, cand: &MediaSummary, cand_ids: &[MediaId], cand_year: Option<u16>, ambiguous_year: bool) -> bool {
    if existing.media_type != cand.media_type {
        return false;
    }
    // Never merge two items that disagree within the same known ID system (e.g. tt111 vs tt222,
    // or tmdb:10 vs tmdb:20): those are provably distinct works in that catalog.
    for id in cand_ids {
        if id.namespace() == OPAQUE_NAMESPACE {
            if !cand.provider_id.is_empty() && existing.opaque_providers.contains(&cand.provider_id) {
                return false;
            }
        } else if existing.namespaces.contains(id.namespace()) && !existing.all_ids.contains(id) {
            return false;
        }
    }
    match (existing.year, cand_year) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => !ambiguous_year,
    }
}

/// Fill any missing fields on `winner` from a matching duplicate `dup`, and attach alternate IDs.
fn merge_into(winner: &mut MediaSummary, dup: &MediaSummary) {
    if winner.poster.is_none() && dup.poster.is_some() {
        winner.poster = dup.poster.clone();
        winner.poster_shape = dup.poster_shape;
    }
    if winner.release_info.is_none() && dup.release_info.is_some() {
        winner.release_info = dup.release_info.clone();
    }
    if winner.rating.is_none() && dup.rating.is_some() {
        winner.rating = dup.rating;
    }
    if winner.description.is_none() && dup.description.is_some() {
        winner.description = dup.description.clone();
    }
    if winner.genres.is_empty() && !dup.genres.is_empty() {
        winner.genres = dup.genres.clone();
    }
    for id in std::iter::once(&dup.id).chain(dup.alternate_ids.iter()) {
        if id != &winner.id && !winner.alternate_ids.contains(id) && winner.alternate_ids.len() < 8 {
            winner.alternate_ids.push(id.clone());
        }
    }
}

/// Normalized comparison key and release year for a search summary.
fn title_and_year(item: &MediaSummary) -> (String, Option<u16>) {
    let (stripped_name, name_year) = strip_trailing_year(&item.name);
    let year = item.release_info.as_deref().and_then(extract_year).or(name_year);
    (normalize_title(stripped_name), year)
}

/// Extract the first plausible 4-digit release year (`1880..=2100`) from strings like
/// `"1999"`, `"2008–2013"`, `"2021-10-22"`, or `"(1999)"`.
pub(crate) fn extract_year(s: &str) -> Option<u16> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i - start == 4
                && let Ok(y) = s[start..i].parse::<u16>()
                && (1880..=2100).contains(&y)
            {
                return Some(y);
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Strip a trailing `(YYYY)` suffix from a title if present, returning `(title, Some(year))`.
fn strip_trailing_year(name: &str) -> (&str, Option<u16>) {
    let trimmed = name.trim();
    if let Some(rest) = trimmed.strip_suffix(')')
        && let Some(open) = rest.rfind('(')
    {
        let inner = rest[open + 1..].trim();
        if inner.len() == 4
            && inner.bytes().all(|b| b.is_ascii_digit())
            && let Ok(y) = inner.parse::<u16>()
            && (1880..=2100).contains(&y)
        {
            let before = rest[..open].trim();
            if !before.is_empty() {
                return (before, Some(y));
            }
        }
    }
    (trimmed, None)
}

/// Fold a title to a punctuation-free, accent-folded, single-spaced lowercase string so
/// minor formatting differences between providers (`Spider-Man: Home` vs `Spider Man - Home`,
/// `Fast & Furious` vs `Fast and Furious`, `Amélie` vs `Amelie`) match cleanly.
pub(crate) fn normalize_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_space = true;
    for ch in raw.chars() {
        if ch == '&' {
            if !last_space {
                out.push(' ');
            }
            out.push_str("and ");
            last_space = true;
            continue;
        }
        // Possessive / contraction apostrophes join rather than split (`Don't` -> `dont`, `Ocean's` -> `oceans`).
        if matches!(ch, '\'' | '\u{2019}' | '\u{2018}') {
            continue;
        }
        let folded = fold_char(ch);
        if folded.is_alphanumeric() {
            for lc in folded.to_lowercase() {
                out.push(lc);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim_end().to_owned()
}

/// Fold common Latin diacritics to their ASCII base character; leaves other scripts untouched.
fn fold_char(c: char) -> char {
    match c {
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'Ç' | 'ç' | 'Ć' | 'ć' | 'Č' | 'č' => 'c',
        'Ð' | 'ð' | 'Ď' | 'ď' => 'd',
        'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' | 'Ě' | 'ě' => 'e',
        'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
        'Ł' | 'ł' => 'l',
        'Ñ' | 'ñ' | 'Ń' | 'ń' | 'Ň' | 'ň' => 'n',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'Ř' | 'ř' => 'r',
        'Ś' | 'ś' | 'Š' | 'š' => 's',
        'Ť' | 'ť' => 't',
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' | 'Ů' | 'ů' => 'u',
        'Ý' | 'ý' | 'Ÿ' | 'ÿ' => 'y',
        'Ź' | 'ź' | 'Ż' | 'ż' | 'Ž' | 'ž' => 'z',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::PosterShape;

    fn item(id: &str, media_type: MediaType, name: &str, year: Option<&str>, provider: &str) -> MediaSummary {
        MediaSummary {
            id: MediaId::from_stremio(id).unwrap(),
            media_type,
            name: name.into(),
            poster: None,
            poster_shape: PosterShape::Poster,
            release_info: year.map(str::to_owned),
            rating: None,
            genres: vec![],
            description: None,
            provider_id: provider.into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        }
    }

    fn group(provider: &str, media_type: MediaType, items: Vec<MediaSummary>) -> SearchGroup {
        SearchGroup {
            provider_id: provider.into(),
            provider_name: provider.into(),
            catalog_name: "Search".into(),
            media_type,
            items,
            error: None,
        }
    }

    #[test]
    fn merges_same_title_across_imdb_tmdb_and_tvdb_and_enriches_metadata() {
        let mut a = item("tt0133093", MediaType::Movie, "The Matrix", Some("1999"), "cinemeta");
        a.poster = Some("https://img.test/matrix.jpg".into());

        let mut b = item("tmdb:603", MediaType::Movie, "The Matrix", Some("1999-03-31"), "tmdb-addon");
        b.rating = Some(8.7);
        b.description = Some("A computer hacker learns about the true nature of reality.".into());

        let mut c = item("tvdb:169", MediaType::Movie, "The Matrix (1999)", None, "tvdb-addon");
        c.genres = vec!["Sci-Fi".into(), "Action".into()];

        let mut groups = vec![
            group("cinemeta", MediaType::Movie, vec![a]),
            group("tmdb-addon", MediaType::Movie, vec![b]),
            group("tvdb-addon", MediaType::Movie, vec![c]),
        ];
        dedup_search_groups(&mut groups);

        assert_eq!(groups.len(), 1, "duplicates merged into first group and empty groups removed");
        assert_eq!(groups[0].items.len(), 1);
        let merged = &groups[0].items[0];
        assert_eq!(merged.id.to_stremio(), "tt0133093");
        assert_eq!(merged.poster.as_deref(), Some("https://img.test/matrix.jpg"));
        assert_eq!(merged.rating, Some(8.7));
        assert_eq!(merged.description.as_deref(), Some("A computer hacker learns about the true nature of reality."));
        assert_eq!(merged.genres, vec!["Sci-Fi", "Action"]);
        assert_eq!(merged.alternate_ids, vec![MediaId::new("tmdb", "603").unwrap(), MediaId::new("tvdb", "169").unwrap()]);
    }

    #[test]
    fn merges_punctuation_accent_and_ampersand_variants_across_id_systems() {
        let mut groups = vec![
            group(
                "p1",
                MediaType::Movie,
                vec![
                    item("tt0211915", MediaType::Movie, "Amélie", Some("2001"), "p1"),
                    item("tt1013752", MediaType::Movie, "Fast & Furious", Some("2009"), "p1"),
                    item("tt10872600", MediaType::Movie, "Spider-Man: No Way Home", Some("2021"), "p1"),
                ],
            ),
            group(
                "p2",
                MediaType::Movie,
                vec![
                    item("tmdb:194", MediaType::Movie, "Amelie", Some("2001"), "p2"),
                    item("tmdb:13804", MediaType::Movie, "Fast and Furious", Some("2009"), "p2"),
                    item("tmdb:634649", MediaType::Movie, "Spider Man - No Way Home", Some("2021"), "p2"),
                ],
            ),
        ];
        dedup_search_groups(&mut groups);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].items.len(), 3);
    }

    #[test]
    fn merges_explicit_alternate_ids_even_with_localized_titles() {
        let a = item("tt0245429", MediaType::Movie, "Spirited Away", Some("2001"), "cinemeta");
        let mut b = item("kitsu:199", MediaType::Movie, "Sen to Chihiro no Kamikakushi", Some("2001"), "kitsu");
        b.alternate_ids.push(MediaId::imdb("tt0245429").unwrap());

        let mut groups = vec![group("cinemeta", MediaType::Movie, vec![a]), group("kitsu", MediaType::Movie, vec![b])];
        dedup_search_groups(&mut groups);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].items.len(), 1);
        assert_eq!(groups[0].items[0].name, "Spirited Away");
        assert_eq!(groups[0].items[0].alternate_ids, vec![MediaId::new("kitsu", "199").unwrap()]);
    }

    #[test]
    fn keeps_remakes_and_different_media_types_separate() {
        let mut groups = vec![
            group(
                "cinemeta",
                MediaType::Movie,
                vec![
                    item("tt0087182", MediaType::Movie, "Dune", Some("1984"), "cinemeta"),
                    item("tt1160419", MediaType::Movie, "Dune", Some("2021"), "cinemeta"),
                    item("tt0116282", MediaType::Movie, "Fargo", Some("1996"), "cinemeta"),
                ],
            ),
            group("tmdb", MediaType::Series, vec![item("tmdb:60622", MediaType::Series, "Fargo", Some("1996"), "tmdb")]),
            // No release year for an ambiguous title ("Dune" exists in both 1984 and 2021): must not guess.
            group("other", MediaType::Movie, vec![item("tmdb:438631", MediaType::Movie, "Dune", None, "other")]),
        ];
        dedup_search_groups(&mut groups);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].items.len(), 3);
        assert_eq!(groups[1].items.len(), 1);
        assert_eq!(groups[2].items.len(), 1);
    }

    #[test]
    fn does_not_merge_two_distinct_ids_in_the_same_namespace() {
        let mut groups = vec![group(
            "cinemeta",
            MediaType::Movie,
            vec![
                item("tt1111111", MediaType::Movie, "Home", Some("2020"), "cinemeta"),
                item("tt2222222", MediaType::Movie, "Home", Some("2020"), "cinemeta"),
            ],
        )];
        dedup_search_groups(&mut groups);
        assert_eq!(groups[0].items.len(), 2, "two distinct IMDb ids with the same title and year stay separate");
    }

    #[test]
    fn merges_missing_year_when_unambiguous_and_series_year_ranges() {
        let mut groups = vec![
            group("cinemeta", MediaType::Series, vec![item("tt0903747", MediaType::Series, "Breaking Bad", Some("2008–2013"), "cinemeta")]),
            group("tvdb", MediaType::Series, vec![item("tvdb:81189", MediaType::Series, "Breaking Bad", Some("2008"), "tvdb")]),
            group("other", MediaType::Series, vec![item("tmdb:1396", MediaType::Series, "Breaking Bad", None, "other")]),
        ];
        dedup_search_groups(&mut groups);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].items.len(), 1);
        assert_eq!(groups[0].items[0].alternate_ids.len(), 2);
    }

    #[test]
    fn preserves_groups_with_errors_even_when_empty() {
        let mut groups = vec![SearchGroup {
            provider_id: "broken".into(),
            provider_name: "Broken".into(),
            catalog_name: "Search".into(),
            media_type: MediaType::Movie,
            items: vec![],
            error: Some("Timed out".into()),
        }];
        dedup_search_groups(&mut groups);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].error.as_deref(), Some("Timed out"));
    }

    #[test]
    fn extracts_years_and_normalizes_titles() {
        assert_eq!(extract_year("1999"), Some(1999));
        assert_eq!(extract_year("2008–2013"), Some(2008));
        assert_eq!(extract_year("2021-10-22"), Some(2021));
        assert_eq!(extract_year("12345"), None);
        assert_eq!(extract_year("no year"), None);
        assert_eq!(normalize_title("Ocean's Eleven"), "oceans eleven");
        assert_eq!(normalize_title("WALL·E"), "wall e");
        assert_eq!(normalize_title("千と千尋の神隠し"), "千と千尋の神隠し");
    }
}
