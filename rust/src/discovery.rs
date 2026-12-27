use super::*;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

// Keep indices rather than cloned Plex metadata and artwork in the home cache.
// The only library mutations happen during connection and watch-history refresh.
#[derive(Default)]
pub(super) struct Cache {
    sizes: (usize, usize, usize),
    day: u64,
    kind: Option<bool>,
    plan: Option<Shelves<usize>>,
}

#[derive(Default)]
pub(super) struct Shelves<T> {
    pub featured: Vec<T>,
    pub picks: Vec<T>,
    pub ranked: Vec<T>,
    pub rows: Vec<(String, Vec<T>)>,
}

pub(super) type Discovery<'a> = Shelves<&'a Title>;

impl Cache {
    #[cfg(test)]
    pub(super) fn get<'a>(&mut self, lib: &'a Library) -> Discovery<'a> {
        self.select(lib, None, 0, &[], None)
    }

    pub(super) fn select<'a>(
        &mut self,
        lib: &'a Library,
        series: Option<bool>,
        day: u64,
        dismissed: &[String],
        server: Option<&Server>,
    ) -> Discovery<'a> {
        let sizes = (lib.movies.len(), lib.shows.len(), lib.ongoing.len());
        if self.sizes != sizes || self.kind != series || self.day != day {
            self.day = day;
            self.kind = series;
            self.plan = None;
            self.sizes = sizes;
        }
        let plan = self
            .plan
            .get_or_insert_with(|| build(lib, series, day, dismissed, server));
        let titles = |ids: &[usize]| {
            ids.iter()
                .map(|&i| {
                    if series == Some(true) {
                        &lib.shows[i]
                    } else if i < lib.movies.len() {
                        &lib.movies[i]
                    } else {
                        &lib.shows[i - lib.movies.len()]
                    }
                })
                .collect()
        };
        Shelves {
            featured: titles(&plan.featured),
            picks: titles(&plan.picks),
            ranked: titles(&plan.ranked),
            rows: plan
                .rows
                .iter()
                .map(|(name, ids)| (name.clone(), titles(ids)))
                .collect(),
        }
    }
}

#[derive(Default)]
pub(super) struct HubCache(pub(super) Cache);

#[cfg(test)]
impl HubCache {
    pub(super) fn get<'a>(&mut self, lib: &'a Library, series: bool) -> Discovery<'a> {
        self.0.select(lib, Some(series), 0, &[], None)
    }
}

fn genres(t: &Title) -> impl Iterator<Item = &str> {
    t.genre.split(',').map(str::trim).filter(|g| !g.is_empty())
}

// Plex does not always return collection tags. Group obvious sequels by their
// common opening words for diversity, but never drop a sequel from the library.
fn franchise(name: &str) -> String {
    name.split([':', '–'])
        .next()
        .unwrap_or(name)
        .split_whitespace()
        .filter(|w| !w.eq_ignore_ascii_case("the"))
        .enumerate()
        .take_while(|(n, word)| {
            *n == 0
                || !(word.eq_ignore_ascii_case("part")
                    || matches!(
                        *word,
                        "II" | "III" | "IV" | "V" | "VI" | "VII" | "VIII" | "IX" | "X"
                    )
                    || word.parse::<u32>().is_ok())
        })
        .map(|(_, word)| word)
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

struct Pool<'a> {
    all: Vec<&'a Title>,
    free: Vec<bool>,
}

impl Pool<'_> {
    // Every row draws from one pool. No title shown in an earlier row is ever
    // used as filler later, even in a small or single-genre library.
    fn take<K: Ord>(
        &mut self,
        count: usize,
        score: impl Fn(&Title) -> Option<K>,
        vary: bool,
    ) -> Vec<usize> {
        if count == 0 {
            return Vec::new();
        }
        let mut candidates: Vec<_> = self
            .all
            .iter()
            .enumerate()
            .filter(|(i, _)| self.free[*i])
            .filter_map(|(i, t)| score(t).map(|key| (Reverse(key), i)))
            .collect();
        if !vary && candidates.len() > count {
            candidates.select_nth_unstable(count);
            candidates.truncate(count);
        }
        candidates.sort_unstable();
        let mut selected = Vec::new();
        let mut families = HashSet::new();
        let mut categories = HashSet::new();
        let mut kinds = HashSet::new();
        // Alternate movies and series first, then relax the genre and franchise preferences.
        for pass in if vary { 0..4 } else { 3..4 } {
            for &(_, i) in &candidates {
                if selected.len() >= count {
                    return selected;
                }
                if !self.free[i] {
                    continue;
                }
                let t = self.all[i];
                let genre = genres(t).next().unwrap_or_default();
                if (pass == 0 && kinds.contains(&t.kind))
                    || (pass <= 1 && categories.contains(genre))
                {
                    continue;
                }
                if pass < 3 && !families.insert(franchise(&t.name)) {
                    continue;
                }
                categories.insert(genre);
                kinds.insert(&t.kind);
                selected.push(i);
                self.free[i] = false;
            }
        }
        selected
    }
}

fn rating(t: &Title) -> u64 {
    (t.rating * 100.).round() as u64
}

fn release(t: &Title) -> (u64, u64) {
    let date = if t.release_date > 0 {
        t.release_date
    } else {
        t.year * 10000
    };
    (date, t.added)
}

// Reserve a few spots for each genre before filling the larger rows. In
// particular, Drama shouldn't absorb all the titles tagged Film Noir as well.
// Each title can appear in only one row, even when Plex gives it many tags.
fn genre_rows(
    pool: &mut Pool<'_>,
    tastes: &HashMap<&str, u64>,
    limit: usize,
) -> Vec<(String, Vec<usize>)> {
    let mut groups = HashMap::<&str, Vec<usize>>::new();
    for (i, t) in pool.all.iter().enumerate() {
        if pool.free[i] {
            for genre in genres(t) {
                groups.entry(genre).or_default().push(i);
            }
        }
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    // Narrow genres get first choice. Stable tie-breaks avoid shuffling
    // posters between visits when equally sized genres share a title.
    groups.sort_unstable_by_key(|(name, ids)| (ids.len(), *name));
    let mut rows = Vec::new();
    for (genre, mut candidates) in groups {
        candidates.sort_by_cached_key(|&i| {
            let t = pool.all[i];
            (t.watched, Reverse(rating(t)), Reverse(release(t)), i)
        });
        rows.push((genre, candidates.into_iter(), Vec::new()));
    }
    for _ in 0..limit {
        for (_, candidates, row) in &mut rows {
            if let Some(i) = candidates.find(|&i| pool.free[i]) {
                row.push(i);
                pool.free[i] = false;
            }
        }
    }
    rows.retain(|(_, _, ids)| !ids.is_empty());
    rows.sort_unstable_by_key(|(g, _, ids)| {
        (
            Reverse(tastes.get(g).copied().unwrap_or_default()),
            Reverse(ids.len()),
            *g,
        )
    });
    rows.into_iter()
        .map(|(g, _, ids)| (g.to_owned(), ids))
        .collect()
}

fn daily(t: &Title, day: u64) -> u64 {
    if day == 0 {
        return 0;
    }
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (day, &t.key).hash(&mut hash);
    hash.finish() % 100
}

fn themes(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|s| s.chars().count() >= 5)
        .map(str::to_lowercase)
        .filter(|s| {
            !matches!(
                s.as_str(),
                "their"
                    | "there"
                    | "after"
                    | "about"
                    | "while"
                    | "which"
                    | "through"
                    | "before"
                    | "where"
                    | "finds"
                    | "become"
                    | "against"
                    | "whose"
                    | "world"
                    | "young"
                    | "first"
            )
        })
}

// Use only the Plex metadata already in memory. An uncommon tag is a much
// stronger signal than a shared Drama tag in a predominantly dramatic library.
fn related(pool: &mut Pool<'_>, seed: &Title, limit: usize, day: u64) -> Vec<usize> {
    let mut frequencies = HashMap::new();
    for t in &pool.all {
        for g in genres(t) {
            *frequencies.entry(g.to_owned()).or_insert(0_u64) += 1;
        }
    }
    let genres_in_seed: HashSet<_> = genres(seed).collect();
    let words: HashSet<_> = themes(&seed.summary).chain(themes(&seed.tagline)).collect();
    let family = franchise(&seed.name);
    let size = pool.all.len().max(1) as u64;
    pool.take(
        limit,
        |t| {
            if t.watched || t.key == seed.key {
                return None;
            }
            let franchise_match = !family.is_empty() && franchise(&t.name) == family;
            let cast = seed
                .cast
                .iter()
                .filter(|a| !a.is_empty() && t.cast.iter().any(|b| a.eq_ignore_ascii_case(b)))
                .take(3)
                .count();
            let tags: u64 = genres(t)
                .filter(|g| genres_in_seed.contains(g))
                .map(|g| 100_u64.saturating_sub(frequencies[g] * 100 / size).max(15))
                .sum();
            let mut common = HashSet::new();
            if !words.is_empty() {
                for word in themes(&t.summary).chain(themes(&t.tagline)) {
                    if words.contains(&word) {
                        common.insert(word);
                    }
                    if common.len() >= 4 {
                        break;
                    }
                }
            }
            let score = 360 * u64::from(franchise_match)
                + tags
                + 90 * cast as u64
                + 36 * common.len() as u64;
            (score >= 55).then_some((
                score + 32 * u64::from(t.kind == seed.kind) + daily(t, day) / 8,
                rating(t),
                t.release_date,
            ))
        },
        false,
    )
}

fn build(
    lib: &Library,
    series: Option<bool>,
    day: u64,
    dismissed: &[String],
    server: Option<&Server>,
) -> Shelves<usize> {
    let all: Vec<_> = match series {
        Some(true) => lib.shows.iter().collect(),
        Some(false) => lib.movies.iter().collect(),
        None => lib.movies.iter().chain(&lib.shows).collect(),
    };
    let kind = series.map(|s| if s { "show" } else { "movie" });
    let mut keys = HashSet::new();
    let mut activity = HashMap::new();
    let mut editions = HashSet::new();
    let edition = |t: &Title| (t.kind.clone(), t.name.trim().to_lowercase(), t.year);

    for t in &lib.ongoing {
        let key = if t.show_key.is_empty() {
            &t.key
        } else {
            &t.show_key
        };
        keys.insert(key);
        keys.insert(&t.key);
        activity
            .entry(key)
            .and_modify(|time: &mut u64| *time = (*time).max(t.last_viewed))
            .or_insert(t.last_viewed);
        editions.insert(edition(t));
    }
    // An episode may have a newer watch timestamp than its parent series.
    // Always use the series title and genre, never a future episode's metadata.
    let mut anchors: Vec<_> = all
        .iter()
        .copied()
        .filter(|t| kind.is_none_or(|k| k == t.kind) && matches!(t.kind.as_str(), "show" | "movie"))
        .filter(|t| {
            activity.contains_key(&t.key) || t.last_viewed > 0 || t.watched || t.offset > 0.
        })
        .collect();
    anchors.sort_by_key(|t| {
        let active = activity.get(&t.key);
        Reverse((
            t.last_viewed.max(active.copied().unwrap_or_default()),
            active.is_some(),
        ))
    });
    let mut signals = HashSet::new();
    anchors.retain(|t| signals.insert(&t.key));
    let mut tastes = HashMap::new();
    for (index, t) in anchors.iter().take(12).enumerate() {
        for g in genres(t) {
            *tastes.entry(g).or_insert(0_u64) += 12 - index as u64;
        }
    }
    let affinity = |t: &Title| {
        genres(t)
            .map(|g| tastes.get(g).copied().unwrap_or_default())
            .sum::<u64>()
    };
    let newest = all.iter().map(|t| t.year).max().unwrap_or_default();
    let fresh = |t: &Title| 12_u64.saturating_sub(newest.saturating_sub(t.year));
    // Ignore alternate Plex editions of a series while one of its episodes is in progress.
    for title in &all {
        if keys.contains(&title.key) {
            editions.insert(edition(title));
        }
    }
    let free: Vec<_> = all
        .iter()
        .map(|t| {
            kind.is_none_or(|k| k == t.kind)
                && !t.name.trim().is_empty()
                && !t.key.is_empty()
                && keys.insert(&t.key)
                && editions.insert(edition(t))
                && continuing::visible(dismissed, server, t)
        })
        .collect();
    let size = free.iter().filter(|v| **v).count();
    let mut pool = Pool { all, free };

    if series.is_some() {
        return hub(pool, size, &anchors, &tastes, newest, day);
    }

    // Keep the spotlight relevant without letting a large batch import dominate.
    let featured = pool.take(
        (size / 5).clamp(1, 5),
        |t| {
            Some((
                !t.wide.is_empty(),
                !t.watched,
                rating(t)
                    + 22 * fresh(t)
                    + affinity(t)
                    + 60 * u64::from(!t.clear_logo.is_empty())
                    + daily(t, day),
                t.added,
            ))
        },
        true,
    );
    let ranked = pool.take(
        (size / 8).clamp(1, 10),
        |t| (t.rating > 0. && !t.poster.is_empty()).then_some((rating(t), t.added)),
        false,
    );
    let picks = pool.take(
        (size / 5).clamp(1, 24),
        |t| {
            (!t.watched && !t.wide.is_empty()).then_some((
                rating(t) + affinity(t) * 7 + 4 * fresh(t) + daily(t, day),
                t.added,
            ))
        },
        true,
    );
    let mut rows = Vec::new();
    let limit = (size / 6).clamp(4, 24);
    let mut add = |title: String, items: Vec<usize>| {
        if !items.is_empty() {
            rows.push((title, items));
        }
    };
    add(
        "New Releases".into(),
        pool.take(limit, |t| (t.year != 0).then_some(release(t)), false),
    );
    if let Some(&seed) = anchors.first() {
        let related = related(&mut pool, seed, limit, day);
        add(format!("Because you watched {}", seed.name), related);
    }
    add(
        "Recently Added".into(),
        pool.take(limit, |t| (t.added > 0).then_some(t.added), false),
    );
    if let Some((genre, _)) = tastes.iter().max_by_key(|(g, weight)| (**weight, **g)) {
        add(
            format!("More {genre} for You"),
            pool.take(
                limit,
                |t| (!t.watched && genres(t).any(|g| &g == genre)).then_some((rating(t), t.year)),
                true,
            ),
        );
    }
    add(
        "Hidden Gems".into(),
        pool.take(
            limit,
            |t| {
                (!t.watched && t.year > 0 && t.year < newest.saturating_sub(3) && t.rating >= 7.)
                    .then_some((rating(t), t.added))
            },
            true,
        ),
    );
    add(
        "Watch Again".into(),
        pool.take(
            limit,
            |t| t.watched.then_some((t.last_viewed, rating(t))),
            false,
        ),
    );
    if rows.len() < 4 {
        let extra = pool.take(limit, |t| Some((affinity(t), rating(t), t.year)), true);
        if !extra.is_empty() {
            rows.push(("Explore Your Library".into(), extra));
        }
    }
    Shelves {
        featured,
        picks,
        ranked,
        rows,
    }
}
fn hub(
    mut pool: Pool<'_>,
    size: usize,
    anchors: &[&Title],
    tastes: &HashMap<&str, u64>,
    newest: u64,
    day: u64,
) -> Shelves<usize> {
    let affinity = |t: &Title| {
        genres(t)
            .map(|g| tastes.get(g).copied().unwrap_or_default())
            .sum::<u64>()
    };
    let fresh = |t: &Title| 12_u64.saturating_sub(newest.saturating_sub(t.year));
    let wide_count = pool
        .all
        .iter()
        .zip(&pool.free)
        .filter(|(t, free)| **free && !t.wide.is_empty())
        .count();
    // Home favors recent releases. Give each library a different opening by
    // spotlighting a well-rated choice from the viewer's preferred genres.
    let count = size.div_ceil(3).clamp(1, 5);
    let mut featured = pool.take(
        count,
        |t| {
            (wide_count < count || !t.wide.is_empty()).then_some((
                !t.wide.is_empty(),
                !t.watched,
                rating(t)
                    + affinity(t) * 4
                    + fresh(t) * 7
                    + 80 * u64::from(!t.clear_logo.is_empty())
                    + daily(t, day),
                t.year,
                t.added,
            ))
        },
        true,
    );
    if let Some(&first) = featured.first() {
        let eligible = |i: usize| {
            let item = pool.all[i];
            !item.wide.is_empty() && (!item.watched || pool.all[first].watched)
        };
        // Give the hub a different opening from Home while keeping a wide
        // image and prioritizing titles that have a Plex title treatment.
        if let Some((index, _)) = featured
            .iter()
            .enumerate()
            .skip(1)
            .filter(|&(_, &i)| eligible(i))
            .min_by_key(|&(_, &i)| pool.all[i].clear_logo.is_empty())
            && (pool.all[first].clear_logo.is_empty()
                || !pool.all[featured[index]].clear_logo.is_empty())
        {
            featured.swap(0, index);
        }
    }
    let limit = size.div_ceil(10).clamp(2, 20);
    let picks = pool.take(
        limit,
        |t| {
            (!t.watched && !t.wide.is_empty()).then_some((
                affinity(t) * 9 + fresh(t) * 16 + rating(t) + daily(t, day),
                t.added,
            ))
        },
        true,
    );
    let ranked = pool.take(
        (size / 10).min(10),
        |t| (t.rating > 0. && !t.poster.is_empty()).then_some((rating(t), t.year)),
        false,
    );
    let mut rows = Vec::new();
    if let Some(&seed) = anchors.first() {
        let related = related(&mut pool, seed, limit, day);
        if !related.is_empty() {
            rows.push((format!("Because you watched {}", seed.name), related));
        }
    }
    let releases = pool.take(
        limit,
        |t| (t.year > 0 && t.year >= newest.saturating_sub(2)).then_some(release(t)),
        false,
    );
    let recent = pool.take(limit, |t| (t.added > 0).then_some(t.added), false);
    if !recent.is_empty() {
        rows.push(("Recently Added".into(), recent));
    }
    if !releases.is_empty() {
        rows.push(("New Releases".into(), releases));
    }
    rows.extend(genre_rows(&mut pool, tastes, limit));
    if rows.len() < 4 {
        let overlooked = pool.take(limit, |t| (!t.watched).then_some((rating(t), t.year)), true);
        if !overlooked.is_empty() {
            rows.push(("Still to Watch".into(), overlooked));
        }
        let rewatch = pool.take(
            limit,
            |t| t.watched.then_some((t.last_viewed, rating(t))),
            false,
        );
        if !rewatch.is_empty() {
            rows.push(("Watch Again".into(), rewatch));
        }
    }
    Shelves {
        featured,
        picks,
        ranked,
        rows,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn title(n: usize) -> Title {
        Title {
            key: n.to_string(),
            name: format!("Story{n}"),
            kind: "movie".into(),
            wide: "/library/art".into(),
            poster: "/library/poster".into(),
            genre: ["Drama", "Action", "Horror", "Comedy", "Adventure"][n % 5].into(),
            added: n as u64 + 1,
            year: 2001 + (n % 25) as u64,
            rating: 7. + (n % 24) as f64 / 10.,
            ..Default::default()
        }
    }

    #[test]
    fn narrow_genres_and_credits_beat_generic_matches() {
        let seed = Title {
            name: "Island Mysteries".into(),
            genre: "Drama, Mystery".into(),
            summary: "Detectives uncover a secret on an island.".into(),
            cast: vec!["Jane".into()],
            ..title(20)
        };
        let mut items: Vec<_> = (0..12)
            .map(|i| Title {
                genre: "Drama".into(),
                ..title(i)
            })
            .collect();
        items[1].genre = "Mystery".into();
        items[2].cast.push("Jane".into());
        items[3].summary = "An island of detectives.".into();
        items[4].name = "Island Mysteries: The Missing".into();
        items[5].genre = "Mystery".into();
        items[5].watched = true;
        let mut pool = Pool {
            all: items.iter().collect(),
            free: vec![true; items.len()],
        };
        let ids = related(&mut pool, &seed, 10, 1);
        assert_eq!(ids[0], 4);
        assert_eq!(
            ids.iter().copied().collect::<HashSet<_>>(),
            HashSet::from([1, 2, 3, 4])
        );
    }

    #[test]
    fn daily_rotation_is_stable_until_the_day_changes() {
        let mut cache = Cache::default();
        let lib = Library {
            movies: (0..200).map(title).collect(),
            ..Default::default()
        };
        let mut keys = |day| {
            cache
                .select(&lib, None, day, &[], None)
                .picks
                .iter()
                .map(|t| t.key.clone())
                .collect::<Vec<_>>()
        };
        let today = keys(441);
        assert_eq!(keys(441), today);
        assert_ne!(keys(442), today);
    }

    #[test]
    fn dismissed_titles_leave_discovery_but_stay_in_the_library() {
        let server = Server {
            name: "test".into(),
            base: "local".into(),
            token: "test".into(),
            id: "id".into(),
        };
        let lib = Library {
            movies: vec![title(1)],
            ..Default::default()
        };
        let hidden = vec![continuing::identifier(&server, &lib.movies[0]).unwrap()];
        let plan = build(&lib, None, 3, &hidden, Some(&server));
        assert!(plan.featured.is_empty());
        assert_eq!(lib.movies.len(), 1);
        assert_eq!(build(&lib, None, 3, &[], Some(&server)).featured.len(), 1);
    }
    #[test]
    fn genre_rows_cover_niche_categories_and_never_repeat_titles() {
        let mut movies: Vec<_> = (0..35).map(title).collect();
        for (i, t) in movies.iter_mut().enumerate() {
            t.genre = if i < 16 {
                format!("Drama, Genre {i}")
            } else {
                "Drama".into()
            };
        }
        let mut pool = Pool {
            all: movies.iter().collect(),
            free: vec![true; movies.len()],
        };
        let rows = genre_rows(&mut pool, &HashMap::from([("Genre 14", 1)]), 10);
        assert_eq!(rows.len(), 17);
        assert_eq!(rows[0].0, "Genre 14");
        let mut seen = HashSet::new();
        for (genre, list) in rows {
            for i in list {
                assert!(genres(&movies[i]).any(|g| g == genre));
                assert!(seen.insert(i));
            }
        }
    }

    #[test]
    fn new_releases_follow_release_day_not_order_imported() {
        let mut lib = Library::default();
        for n in 1..=90 {
            let mut item = title(n);
            item.year = 2026;
            item.release_date = 20260101 + n as u64 % 28;
            item.added = 100 - n as u64;
            lib.movies.push(item);
        }
        for plan in [
            Cache::default().get(&lib),
            HubCache::default().get(&lib, false),
        ] {
            let releases = &plan.rows.iter().find(|r| r.0 == "New Releases").unwrap().1;
            assert!(
                releases
                    .windows(2)
                    .all(|pair| release(pair[0]) >= release(pair[1]))
            );
        }
    }

    #[test]
    fn avoid_adjacent_sequels_and_mix_in_series() {
        assert_eq!(
            franchise("The Godfather"),
            franchise("The Godfather Part II")
        );
        assert_eq!(franchise("Avatar"), franchise("Avatar: The Way of Water"));
        assert_eq!(franchise("Title 2"), franchise("Title IV"));
        let mut lib = Library::default();
        lib.movies.extend((0..400).map(title));
        for n in 410..430 {
            lib.shows.push(Title {
                kind: "show".into(),
                ..title(n)
            });
        }
        let s = Cache::default().get(&lib);
        for row in [s.featured, s.picks] {
            assert_ne!(row[0].kind, row[1].kind);
        }
    }

    #[test]
    fn home_is_diverse_and_never_repeats_a_title() {
        let mut lib = Library::default();
        lib.movies.extend((0..400).map(title));
        // Batch import of sequels should not take over the spotlight.
        for (n, item) in lib.movies.iter_mut().enumerate().skip(395) {
            item.name = format!("Same series: Part {n}");
            item.rating = 10.;
        }
        let mut show = title(901);
        show.kind = "show".into();
        show.name = "Current series".into();
        show.last_viewed = 100;
        lib.shows.push(show.clone());
        lib.shows.push(Title {
            key: "902".into(),
            ..show.clone()
        });
        lib.ongoing.push(Title {
            key: "999".into(),
            kind: "episode".into(),
            show_key: show.key.clone(),
            ..Default::default()
        });
        lib.ongoing.push(lib.movies[26].clone());

        let s = Cache::default().get(&lib);
        let mut names = HashSet::new();
        for t in s
            .featured
            .iter()
            .chain(&s.ranked)
            .chain(&s.picks)
            .chain(s.rows.iter().flat_map(|(_, row)| row))
        {
            assert!(names.insert(&t.name));
            assert_ne!(t.name, show.name);
            assert_ne!(t.key, "26");
        }
        assert_eq!(s.featured.len(), 5);
        assert!(
            s.featured
                .iter()
                .filter(|t| t.name.starts_with("Same series"))
                .count()
                <= 1
        );
        assert_eq!(s.ranked.len(), 10);
        assert!(s.ranked.windows(2).all(|p| p[0].rating >= p[1].rating));
        assert_eq!(s.picks.len(), 24);
        let because: Vec<_> = s
            .rows
            .iter()
            .filter(|(name, _)| name.starts_with("Because you watched"))
            .collect();
        assert_eq!(because.len(), 1);
        assert!(because[0].0.contains(&show.name));
        assert!(because[0].1.iter().all(|t| t.genre == show.genre));
    }

    #[test]
    fn hubs_are_typed_and_exclude_active_episode_spoilers() {
        let mut lib = Library::default();
        lib.movies.extend((0..400).map(title));
        for n in 410..499 {
            lib.shows.push(Title {
                kind: "show".into(),
                ..title(n)
            });
        }
        lib.shows.push(Title {
            kind: "episode".into(),
            ..title(999)
        });
        lib.ongoing.push(Title {
            key: "999".into(),
            kind: "episode".into(),
            last_viewed: 200,
            show_key: "417".into(),
            ..Default::default()
        });
        lib.shows[0].last_viewed = 100;
        let mut cache = HubCache::default();
        for (series, kind) in [(true, "show"), (false, "movie")] {
            let s = cache.get(&lib, series);
            let mut keys = HashSet::new();

            for item in s
                .featured
                .iter()
                .chain(&s.ranked)
                .chain(&s.picks)
                .chain(s.rows.iter().flat_map(|(_, titles)| titles))
            {
                assert_eq!(item.kind, kind);
                assert_ne!(item.key, "417");
                assert!(keys.insert(&item.key));
            }
            assert_eq!(s.featured.len(), 5);
            if series {
                assert!(
                    s.rows
                        .iter()
                        .any(|(name, _)| name == "Because you watched Story417")
                );
            }
            assert!(s.featured.iter().all(|t| !t.wide.is_empty()));
            assert!(s.picks.len() >= 8);
            assert!(s.rows.iter().any(|(name, _)| name == "Recently Added"));
            assert!(s.rows.iter().any(|(name, _)| {
                ["Drama", "Adventure", "Action", "Comedy", "Horror"].contains(&name.as_str())
            }));
            assert_eq!(
                s.rows
                    .iter()
                    .filter(|(name, _)| name.starts_with("Because you watched"))
                    .count(),
                usize::from(series)
            );
        }
    }

    #[test]
    fn small_hub_has_its_own_opening_and_respects_missing_art() {
        let mut lib = Library::default();
        let mut cache = HubCache::default();
        assert!(cache.get(&lib, false).featured.is_empty());
        lib.movies.extend((0..15).map(title));
        for t in &mut lib.movies {
            t.year = 2024;
            t.rating = 8.;
        }
        lib.movies[8].wide.clear();
        let s = cache.get(&lib, false);
        assert!(s.featured.iter().all(|t| !t.wide.is_empty()));
        assert_ne!(
            s.featured[0].key,
            Cache::default().get(&lib).featured[0].key
        );
        assert!(cache.get(&lib, true).featured.is_empty());
    }
    #[test]
    fn a_small_library_never_fills_rows_with_duplicates() {
        let mut cache = Cache::default();
        let mut lib = Library::default();
        assert!(cache.get(&lib).featured.is_empty());
        lib.movies.push(title(42));
        let s = cache.get(&lib);
        assert_eq!(s.featured.len(), 1);
        assert!(s.rows.is_empty() && s.picks.is_empty() && s.ranked.is_empty());
        lib.ongoing.push(lib.movies[0].clone());
        assert!(cache.get(&lib).featured.is_empty());
    }
}
