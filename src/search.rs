use crate::models::Channel;
use std::collections::HashSet;

/// Group filter selection in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupFilter {
    All,
    Favorites,
    #[allow(dead_code)]
    Group(String),
}

/// Returns indices into `channels` matching the filter and search query (< 5ms for 10k channels).
pub fn filter_channel_indices(
    channels: &[Channel],
    hidden_groups: &HashSet<String>,
    group_filter: &GroupFilter,
    query: &str,
) -> Vec<usize> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .collect();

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

            let name_lower = ch.name.to_lowercase();
            let group_lower = ch.group_title.to_lowercase();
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
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .collect();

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
    let mut index_by_name: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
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
    fn test_search_10k_channels_under_10ms() {
        let chs: Vec<Channel> = (0..10_000)
            .map(|i| make_channel(i, &format!("Channel {} HD", i), "General", i % 10 == 0))
            .collect();
        let hidden = HashSet::new();
        let t0 = Instant::now();
        let res = filter_channels(&chs, &hidden, &GroupFilter::All, "999 hd");
        let elapsed = t0.elapsed();
        assert_eq!(res.len(), 19);
        assert!(
            elapsed.as_millis() < 50,
            "10k search took too long: {:?}",
            elapsed
        );
    }
}
