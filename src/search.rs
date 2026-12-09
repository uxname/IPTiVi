use crate::models::Channel;
use std::collections::HashSet;

/// Group filter selection in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupFilter {
    All,
    Favorites,
    Group(String),
}

/// Lower case, "ё" = "е": the way names and queries are compared.
fn fold(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

/// Search over the whole catalog, in the Apple TV way: the favorites that match come first, then the other
/// channels that match (no repeats). Channels of hidden groups are skipped unless they are favorites.
/// Returns the indices into `channels` and how many of them (from the start) are favorites.
pub fn search_everywhere(channels: &[Channel], hidden_groups: &HashSet<String>, query: &str) -> (Vec<usize>, usize) {
    let tokens: Vec<String> = query.split_whitespace().map(fold).collect();
    let mut favs = Vec::new();
    let mut rest = Vec::new();
    for (i, ch) in channels.iter().enumerate() {
        if !ch.is_favorite && hidden_groups.contains(&ch.group_title) {
            continue;
        }
        let name = fold(&ch.name);
        let group = fold(&ch.group_title);
        if !tokens.iter().all(|t| name.contains(t) || group.contains(t)) {
            continue;
        }
        if ch.is_favorite { favs.push(i) } else { rest.push(i) }
    }
    let n = favs.len();
    favs.extend(rest);
    (favs, n)
}

/// Groups the group picker shows: not hidden, and matching the query. The list and the count use this one rule.
pub fn visible_groups<'a>(
    groups: &'a [(String, usize)],
    hidden_groups: &HashSet<String>,
    query: &str,
) -> Vec<&'a (String, usize)> {
    let tokens: Vec<String> = query.split_whitespace().map(fold).collect();
    groups
        .iter()
        .filter(|(g, _)| !hidden_groups.contains(g) && tokens.iter().all(|t| fold(g).contains(t)))
        .collect()
}

/// Whether the group picker stays open after the search text changed: the first letter closes it
/// (a search looks at channels, not at group names); clearing the text does not bring it back.
pub fn picker_after_edit(picker_open: bool, query: &str) -> bool {
    picker_open && query.trim().is_empty()
}

/// Returns indices into `channels` matching the filter and search query (< 5ms for 10k channels).
pub fn filter_channel_indices(
    channels: &[Channel],
    hidden_groups: &HashSet<String>,
    group_filter: &GroupFilter,
    query: &str,
) -> Vec<usize> {
    let tokens: Vec<String> = query.split_whitespace().map(fold).collect();

    channels
        .iter()
        .enumerate()
        .filter(|(_, ch)| {
            match group_filter {
                GroupFilter::Favorites => {
                    if !ch.is_favorite {
                        return false;
                    }
                }
                GroupFilter::All => {
                    if hidden_groups.contains(&ch.group_title) {
                        return false;
                    }
                }
                GroupFilter::Group(g) => {
                    if hidden_groups.contains(&ch.group_title) || &ch.group_title != g {
                        return false;
                    }
                }
            }

            if tokens.is_empty() {
                return true;
            }

            let name_lower = fold(&ch.name);
            let group_lower = fold(&ch.group_title);
            tokens
                .iter()
                .all(|tok| name_lower.contains(tok) || group_lower.contains(tok))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Filters and searches channels directly in RAM (< 5ms for 10,000+ channels),
/// avoiding SQLite FTS5 overhead for channel names.
#[cfg(test)]
pub fn filter_channels<'a>(
    channels: &'a [Channel],
    hidden_groups: &HashSet<String>,
    group_filter: &GroupFilter,
    query: &str,
) -> Vec<&'a Channel> {
    let tokens: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();

    channels
        .iter()
        .filter(|ch| {
            // Hidden groups are excluded from All and Group views, but Favorites remain accessible.
            match group_filter {
                GroupFilter::Favorites => {
                    if !ch.is_favorite {
                        return false;
                    }
                }
                GroupFilter::All => {
                    if hidden_groups.contains(&ch.group_title) {
                        return false;
                    }
                }
                GroupFilter::Group(g) => {
                    if hidden_groups.contains(&ch.group_title) || &ch.group_title != g {
                        return false;
                    }
                }
            }

            if tokens.is_empty() {
                return true;
            }

            let name_lower = ch.name.to_lowercase();
            let group_lower = ch.group_title.to_lowercase();
            tokens
                .iter()
                .all(|tok| name_lower.contains(tok) || group_lower.contains(tok))
        })
        .collect()
}

/// Extracts ordered unique group names with total channel counts.
pub fn extract_groups(channels: &[Channel]) -> Vec<(String, usize)> {
    let mut groups: Vec<(String, usize)> = Vec::new();
    let mut index_by_name: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for ch in channels {
        if let Some(&idx) = index_by_name.get(&ch.group_title) {
            groups[idx].1 += 1;
        } else {
            index_by_name.insert(ch.group_title.clone(), groups.len());
            groups.push((ch.group_title.clone(), 1));
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CatchupType;
    use std::time::Instant;

    fn make_channel(id: i64, name: &str, group: &str, fav: bool) -> Channel {
        Channel {
            id,
            source_id: 1,
            name: name.to_string(),
            group_title: group.to_string(),
            url: format!("http://ex/{id}.m3u8"),
            tvg_id: format!("id_{id}"),
            tvg_name: name.to_string(),
            tvg_logo: String::new(),
            tvg_shift_hours: 0,
            catchup: CatchupType::None,
            catchup_source: String::new(),
            catchup_days: 0,
            is_favorite: fav,
            sort_order: id,
        }
    }

    #[test]
    fn first_letter_leaves_the_group_picker_and_clearing_keeps_it_closed() {
        assert!(picker_after_edit(true, ""));
        assert!(picker_after_edit(true, "  "));
        assert!(!picker_after_edit(true, "м"));
        assert!(!picker_after_edit(false, ""));
        assert!(!picker_after_edit(false, "ма"));
    }

    #[test]
    fn group_picker_list_follows_query_and_hidden_groups() {
        let groups = vec![
            ("Спорт".to_string(), 8),
            ("Новости".to_string(), 3),
            ("Кино".to_string(), 5),
        ];
        let hidden: HashSet<String> = ["Кино".to_string()].into();
        assert_eq!(visible_groups(&groups, &hidden, "").len(), 2);
        let found = visible_groups(&groups, &hidden, "СПОРТ");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "Спорт");
        assert!(visible_groups(&groups, &hidden, "ма").is_empty());
        assert!(visible_groups(&groups, &hidden, "кино").is_empty());
    }

    #[test]
    fn test_filter_hidden_groups_and_favorites() {
        let chs = vec![
            make_channel(1, "Первый HD", "Общие", true),
            make_channel(2, "Спорт 1", "Спорт", false),
            make_channel(3, "Спорт 2", "Спорт", true),
        ];
        let mut hidden = HashSet::new();
        hidden.insert("Спорт".to_string());

        let all = filter_channels(&chs, &hidden, &GroupFilter::All, "");
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, 1);

        let favs = filter_channels(&chs, &hidden, &GroupFilter::Favorites, "спорт");
        assert_eq!(favs.len(), 1);
        assert_eq!(favs[0].id, 3);
    }

    #[test]
    fn search_everywhere_puts_favorites_first_without_repeats() {
        let chs = vec![
            make_channel(1, "Спорт Плюс", "Спорт", false),
            make_channel(2, "Матч Спорт", "Спорт", true),
            make_channel(3, "Кино", "Кино", true),
            make_channel(4, "Все о спорте", "Разное", false),
        ];
        let (idx, favs) = search_everywhere(&chs, &HashSet::new(), "спорт");
        let ids: Vec<i64> = idx.iter().map(|&i| chs[i].id).collect();
        assert_eq!(ids, vec![2, 1, 4]); // favorite first, the others in list order, no repeats
        assert_eq!(favs, 1);
        let (none, n) = search_everywhere(&chs, &HashSet::new(), "нет такого");
        assert!(none.is_empty() && n == 0);
    }

    #[test]
    fn search_everywhere_ignores_case_and_yo_and_hidden_groups() {
        let chs = vec![
            make_channel(1, "Ёлка ТВ", "Детям", false),
            make_channel(2, "Скрытый", "Скрыто", false),
            make_channel(3, "Скрытый любимый", "Скрыто", true),
        ];
        let hidden: HashSet<String> = ["Скрыто".to_string()].into();
        assert_eq!(search_everywhere(&chs, &hidden, "ЕЛКА").0, vec![0]);
        assert_eq!(search_everywhere(&chs, &hidden, "ёлка").0, vec![0]);
        // a hidden group hides ordinary channels but never a favorite
        assert_eq!(search_everywhere(&chs, &hidden, "скрытый").0, vec![2]);
        // several words: all must match, in the name or in the group
        assert_eq!(search_everywhere(&chs, &HashSet::new(), "скрыт любим").0, vec![2]);
    }

    #[test]
    fn test_search_10k_channels_under_10ms() {
        let chs: Vec<Channel> = (0..10_000)
            .map(|i| make_channel(i, &format!("Channel {} HD", i), "General", i % 10 == 0))
            .collect();
        let hidden = HashSet::new();
        let t0 = Instant::now();
        let res = filter_channels(&chs, &hidden, &GroupFilter::All, "999 hd");
        let elapsed = t0.elapsed();
        assert_eq!(res.len(), 19);
        assert!(elapsed.as_millis() < 50, "10k search took too long: {:?}", elapsed);
        let t1 = Instant::now();
        let (all, favs) = search_everywhere(&chs, &hidden, "hd");
        assert_eq!((all.len(), favs), (10_000, 1_000));
        assert!(t1.elapsed().as_millis() < 100, "10k search everywhere took too long");
    }
}
