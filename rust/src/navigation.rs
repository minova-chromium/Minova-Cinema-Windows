//! Search and Settings are temporary pages. Their contents can change without
//! resetting the library scroll area, selection or an open collection.
use super::*;
use std::mem::take;

pub(super) struct Location {
    tab: Tab,
    hero: usize,
    rails: std::collections::HashMap<String, usize>,
    grid_mode: bool,
    query: String,
    genre: String,
    sort: usize,
    detail: Option<Title>,
    trail: Vec<DetailPage>,
    season: u64,
    episodes: Vec<Title>,
    people: people::People,
}

impl Preview {
    pub(super) fn clear_editor(&mut self) {
        self.manual = false;
        self.host.clear();
        self.token.clear();
    }
    pub(super) fn visit(&mut self, tab: Tab, ui: &Ui) {
        if self.lists.modal() {
            return;
        }
        self.shortcuts.cancel_capture();
        ui.ctx().request_repaint();
        if self.tab == Tab::Settings && tab != Tab::Settings {
            self.clear_editor();
        }
        if matches!(tab, Tab::Search | Tab::Settings) {
            if tab == self.tab && self.detail.is_none() {
                if tab == Tab::Search {
                    self.focus_search = true;
                } else if !self.detours.is_empty() {
                    self.back();
                }
                return;
            }
            if self.detours.last().is_some_and(|p| p.tab == tab) {
                self.restore_location();
                return;
            }
            self.cancel_job();
            // The same Search tab can be reopened from its own detail view.
            if self.detours.len() >= 4 {
                self.detours.remove(1);
            }
            self.detours.push(Location {
                tab: self.tab,
                hero: take(&mut self.hero),
                rails: take(&mut self.rails),
                grid_mode: take(&mut self.grid_mode),
                query: self.query.clone(),
                genre: take(&mut self.genre),
                sort: take(&mut self.sort),
                detail: self.detail.take(),
                trail: take(&mut self.trail),
                season: take(&mut self.season),
                episodes: take(&mut self.episodes),
                people: take(&mut self.people),
            });
        } else {
            self.cancel_job();
            self.detours.clear();
            self.detail = None;
            self.trail.clear();
            self.episodes.clear();
            self.genre.clear();
            self.sort = 0;
            self.rails.clear();
            ui.data_mut(|d| d.remove::<Id>(Id::new("return-card")));
            self.hero = 0;
            self.grid_mode = false;
            self.people = Default::default();
            self.saved.reset_navigation();
            self.lists.reset_navigation();
            if matches!(tab, Tab::Home | Tab::Movies | Tab::Series) {
                ui.data_mut(|d| d.insert_temp(Id::new("go-home"), true));
                if let Some(h) = &mut self.history {
                    h.refresh_soon()
                }
            }
        }
        self.tab = tab;
        self.focus_search = tab == Tab::Search;
    }

    pub(super) fn restore_location(&mut self) -> bool {
        let Some(p) = self.detours.pop() else {
            return false;
        };
        self.cancel_job();
        self.shortcuts.cancel_capture();
        self.tab = p.tab;
        self.hero = p.hero;
        self.rails = p.rails;
        self.grid_mode = p.grid_mode;
        if p.tab == Tab::Search {
            self.query = p.query;
        }
        self.focus_search = false;
        self.genre = p.genre;
        self.sort = p.sort;
        self.detail = p.detail;
        self.trail = p.trail;
        self.episodes = p.episodes;
        self.people = p.people;
        self.season = p.season;
        if self.detail.is_some()
            && let Some(h) = &mut self.history
        {
            h.refresh_soon();
        }
        if self.episodes.is_empty()
            && self
                .detail
                .as_ref()
                .is_some_and(|t| matches!(t.kind.as_str(), "show" | "season"))
            && let Some(show) = self.detail.take()
        {
            self.open(show);
        }
        true
    }
}
