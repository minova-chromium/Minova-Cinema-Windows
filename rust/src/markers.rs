//! Plex markers and seek previews belong to one playback session. Closing the
//! session drops both channels, so a late reply can never affect another title.
use super::*;
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Debug, PartialEq)]
struct Cue {
    label: &'static str,
    start: u64,
    end: u64,
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

#[derive(Debug)]
struct Chapter {
    name: String,
    start: u64,
    thumb: String,
}

fn chapters(item: &Value) -> Vec<Chapter> {
    let duration = number(&item["duration"]).unwrap_or(0);
    let mut list = item["Chapter"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|chapter| {
            let start = number(&chapter["startTimeOffset"])?;
            if duration > 0 && start >= duration {
                return None;
            }
            let name = chapter["tag"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| chapter["title"].as_str())
                .unwrap_or_default()
                .trim()
                .to_owned();
            let thumb = chapter["thumb"]
                .as_str()
                .filter(|s| s.starts_with("/library/"))
                .unwrap_or_default()
                .to_owned();
            Some(Chapter { name, start, thumb })
        })
        .take(512)
        .collect::<Vec<_>>();
    list.sort_by_key(|c| c.start);
    list.dedup_by_key(|c| c.start);
    for (i, c) in list.iter_mut().enumerate() {
        if c.name.is_empty() {
            c.name = format!("Chapter {}", i + 1);
        }
    }
    list
}

fn auto_target(cue: &Cue, options: cinema::Options, skipped: &mut Vec<u64>) -> Option<u64> {
    let enabled = match cue.label {
        "Skip Intro" => options.intro,
        "Skip Credits" => options.credits,
        _ => false,
    };
    if enabled && !skipped.contains(&cue.start) {
        // A backward seek into a skipped intro must let the viewer watch it.
        skipped.push(cue.start);
        Some(cue.end)
    } else {
        None
    }
}

fn cues(item: &Value) -> Vec<Cue> {
    item["Marker"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let label = match m["type"].as_str()?.to_ascii_lowercase().as_str() {
                "intro" => "Skip Intro",
                "credits" => "Skip Credits",
                _ => return None,
            };
            let start = number(&m["startTimeOffset"])?;
            let end = number(&m["endTimeOffset"])?;
            (start < end).then_some(Cue { label, start, end })
        })
        .take(64)
        .collect()
}

fn indexed_part(item: &Value, path: &str) -> Option<u64> {
    // A movie can have several encodes with different lengths or edits. Never
    // borrow a thumbnail from a different encode just because it has an index.
    let id = path
        .strip_prefix("/library/parts/")?
        .split_once('/')?
        .0
        .parse::<u64>()
        .ok()?;
    let part = item["Media"]
        .as_array()?
        .iter()
        .flat_map(|m| m["Part"].as_array().into_iter().flatten())
        .find(|part| number(&part["id"]) == Some(id))?;
    part["indexes"]
        .as_str()?
        .split([',', ' '])
        .any(|s| s.eq_ignore_ascii_case("sd"))
        .then_some(id)
}

fn bucket(time: f64, duration_ms: u64) -> Option<u64> {
    if !time.is_finite() || time < 0. {
        return None;
    }
    let mut ms = (time * 1000.) as u64;
    if duration_ms > 0 {
        ms = ms.min(duration_ms - 1);
    }
    Some(ms / 2000 * 2000)
}

enum Reply {
    Loaded(Vec<Cue>, Vec<Chapter>, bool, u64),
    Image(u64, Option<image::RgbaImage>),
}

#[derive(Default)]
pub(super) struct Markers {
    cues: Vec<Cue>,
    chapters: Vec<Chapter>,
    file_chapters_read: bool,
    skipped: Vec<u64>,
    duration_ms: u64,
    replies: Option<mpsc::Receiver<Reply>>,
    requests: Option<mpsc::SyncSender<u64>>,
    indexed: bool,
    metadata_read: bool,
    busy: bool,
    hover: Option<(u64, Instant)>,
    cache: VecDeque<(u64, Option<TextureHandle>)>,
    preview_pass: Option<u64>,
}

impl Markers {
    pub(super) fn begin(&mut self, server: Option<&Server>, item: Option<&Title>, ctx: &Context) {
        *self = Self::default();
        let (Some(server), Some(item)) = (server, item) else {
            return;
        };
        let Ok(key) = item.key.parse::<u64>() else {
            return;
        };
        let (server, part, ctx) = (server.clone(), item.part.clone(), ctx.clone());
        let (requests, queue) = mpsc::sync_channel(1);
        let (tx, replies) = mpsc::sync_channel(1);
        self.requests = Some(requests);
        self.replies = Some(replies);
        std::thread::spawn(move || {
            let Ok(payload) = server.get(&format!(
                "/library/metadata/{key}?includeMarkers=1&includeChapters=1"
            )) else {
                return;
            };
            let item = &payload["MediaContainer"]["Metadata"][0];
            if number(&item["ratingKey"]) != Some(key) {
                return;
            }
            let index = indexed_part(item, &part);
            let duration = number(&item["duration"]).unwrap_or_default();
            let loaded = Reply::Loaded(cues(item), chapters(item), index.is_some(), duration);
            drop(payload);
            if tx.send(loaded).is_err() {
                return;
            }
            ctx.request_repaint();
            let Some(id) = index else { return };
            while let Ok(ms) = queue.recv() {
                let path = format!("/library/parts/{id}/indexes/sd/{ms}");
                let img = server.preview(&path).map(|img| {
                    if img.width() > 320 || img.height() > 180 {
                        image::DynamicImage::ImageRgba8(img)
                            .thumbnail(320, 180)
                            .into_rgba8()
                    } else {
                        img
                    }
                });
                if tx.send(Reply::Image(ms, img)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
    }

    fn receive(&mut self, ctx: &Context) {
        let Some(rx) = &self.replies else { return };
        match rx.try_recv() {
            Ok(Reply::Loaded(cues, chapters, indexed, duration)) => {
                self.cues = cues;
                self.chapters = chapters;
                self.indexed = indexed;
                self.metadata_read = true;
                self.duration_ms = duration;
            }
            Ok(Reply::Image(ms, img)) => {
                self.busy = false;
                // Cache misses too, so pausing over a missing tile does not
                // issue a new request on every frame.
                if self.cache.len() == 24 {
                    self.cache.pop_front();
                }
                self.cache
                    .push_back((ms, img.map(|i| texture(ctx, "Seek preview", i))));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.replies = None;
                self.requests = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    pub(super) fn preview_status(&self) -> &'static str {
        if self.indexed && self.requests.is_some() {
            if self.cache.front().is_some_and(|(_, image)| image.is_none()) {
                "Plex index found · Last image missing"
            } else {
                "Plex preview index available"
            }
        } else if !self.metadata_read && self.replies.is_some() {
            "Checking with Plex…"
        } else if self.metadata_read && !self.indexed {
            "No preview index for this file"
        } else {
            "Couldn’t check with Plex"
        }
    }

    pub(super) fn update(
        &mut self,
        ctx: &Context,
        p: &mut video::Player,
        options: cinema::Options,
    ) -> Option<&'static str> {
        self.receive(ctx);
        // mpv can expose embedded chapters even for a local file or a Plex
        // library without chapter analysis. Prefer Plex's named stills when present.
        if !self.file_chapters_read
            && (self.metadata_read || self.replies.is_none())
            && self.chapters.is_empty()
            && p.ready
            && !p.error
            && p.frames > 0
            && p.duration > 0.
        {
            self.file_chapters_read = true;
            let count = p
                .get("chapter-list/count")
                .parse::<usize>()
                .unwrap_or_default()
                .min(512);
            for index in 0..count {
                let Ok(time) = p.get(&format!("chapter-list/{index}/time")).parse::<f64>() else {
                    continue;
                };
                if !time.is_finite() || time < 0. || time >= p.duration {
                    continue;
                }
                let mut name = p.get(&format!("chapter-list/{index}/title"));
                if name.trim().is_empty() {
                    name = format!("Chapter {}", index + 1);
                }
                self.chapters.push(Chapter {
                    name,
                    start: (time * 1000.) as u64,
                    thumb: String::new(),
                });
            }
            self.chapters.sort_by_key(|chapter| chapter.start);
            self.chapters.dedup_by_key(|chapter| chapter.start);
        }
        if !p.ready || p.error || p.paused || p.finished || p.duration <= 0. || p.frames == 0 {
            return None;
        }
        let ms = (p.position * 1000.) as u64;
        let cue = self.cues.iter().find(|c| (c.start..c.end).contains(&ms))?;
        let end = auto_target(cue, options, &mut self.skipped)?;
        p.seek((end as f64 / 1000.).min(p.duration));
        Some(if cue.label == "Skip Intro" {
            "Intro skipped"
        } else {
            "Credits skipped"
        })
    }

    pub(super) fn count(&self) -> usize {
        self.chapters.len()
    }

    pub(super) fn timeline(&self, ui: &Ui, bar: Rect, duration: f64) {
        if duration <= 0. {
            return;
        }
        let mut previous = bar.left();
        for chapter in &self.chapters {
            let x = bar.left() + bar.width() * (chapter.start as f64 / (duration * 1000.)) as f32;
            if x - previous > 4. && x < bar.right() - 3. {
                fill(
                    ui,
                    boxat(x - 1., bar.top() - 1., 2., bar.height() + 2.),
                    0,
                    INK,
                );
                previous = x;
            }
        }
    }

    pub(super) fn chapter_at(&self, seconds: f64) -> Option<&str> {
        let position = (seconds * 1000.) as u64;
        self.chapters
            .iter()
            .rev()
            .find(|c| c.start <= position)
            .map(|c| c.name.as_str())
    }

    pub(super) fn menu(
        &mut self,
        ui: &mut Ui,
        p: &mut video::Player,
        art: &mut Option<art::Art>,
        opening: bool,
    ) -> bool {
        if self.chapters.is_empty() {
            cinema::empty(
                ui,
                if self.replies.is_some() && !self.metadata_read {
                    "Loading chapters…"
                } else {
                    "No chapters available for this video."
                },
            );
            return false;
        }
        let position = (p.position * 1000.) as u64;
        let active = self.chapters.iter().rposition(|c| c.start <= position);
        for (i, c) in self.chapters.iter().enumerate() {
            let seconds = c.start as f64 / 1000.;
            let selected = active == Some(i);
            let stamp = clock(seconds);
            let caption = if selected {
                format!("{stamp}   ·   Now playing")
            } else {
                stamp
            };
            // Some libraries have a seek index but no per-chapter stills.
            // Use the same single-flight queue as scrubbing for visible rows only.
            let fallback = if c.thumb.is_empty()
                && self.indexed
                && ui.is_rect_visible(Rect::from_min_size(
                    ui.next_widget_position(),
                    vec2(ui.available_width(), 74.),
                ))
                && let Some(ms) = bucket(seconds, self.duration_ms)
            {
                if let Some((_, image)) = self.cache.iter().find(|(t, _)| *t == ms) {
                    image.as_ref()
                } else {
                    if !self.busy
                        && let Some(tx) = &self.requests
                    {
                        self.busy = tx.try_send(ms).is_ok();
                    }
                    None
                }
            } else {
                None
            };
            let row = cinema::Entry {
                name: &c.name,
                caption: &caption,
                image: &c.thumb,
                active: selected,
                watched: false,
                progress: 0.,
            };
            if row.row(ui, art, fallback, opening && selected) {
                p.seek(seconds);
                return true;
            }
        }
        false
    }

    pub(super) fn skip(
        &mut self,
        ui: &Ui,
        r: Rect,
        p: &mut video::Player,
        controls: bool,
        menu_open: bool,
    ) {
        if !p.ready || p.error || p.finished || p.duration <= 0. || menu_open {
            return;
        }
        if controls && self.preview_pass == Some(ui.ctx().cumulative_pass_nr()) {
            return;
        }
        let ms = (p.position * 1000.) as u64;
        let Some(cue) = self.cues.iter().find(|c| (c.start..c.end).contains(&ms)) else {
            return;
        };
        // Keep the target stationary when the pointer wakes the toolbar.
        let button = boxat(r.right() - 194., r.bottom() - 174., 156., 44.);
        if r.contains_rect(button) && action(ui, button, cue.label, NEXT, true) {
            // Seeking to the actual marker end preserves mid-credit scenes.
            // At EOF the normal mpv event drives watch history and autoplay.
            p.seek((cue.end as f64 / 1000.).min(p.duration));
        }
    }

    pub(super) fn preview(&mut self, ui: &Ui, anchor: Pos2, time: f64) {
        let ctx = ui.ctx();
        self.preview_pass = Some(ctx.cumulative_pass_nr());
        self.receive(ctx);
        if !self.indexed {
            return;
        }
        let Some(ms) = bucket(time, self.duration_ms) else {
            return;
        };
        let hover = self.hover.get_or_insert_with(|| (ms, Instant::now()));
        if hover.0 != ms {
            *hover = (ms, Instant::now());
        }
        if let Some((_, img)) = self.cache.iter().find(|(t, _)| *t == ms) {
            if let Some(img) = img {
                let bounds = ui.clip_rect().shrink(10.);
                let bottom = anchor.y - 7.;
                let aspect = img.aspect_ratio();
                let width = 216_f32
                    .min(bounds.width())
                    .min((bottom - bounds.top()).min(136.) * aspect);
                if width >= 48. {
                    let left =
                        (anchor.x - width * 0.5).clamp(bounds.left(), bounds.right() - width);
                    let height = width / aspect;
                    let frame = boxat(left, bottom - height, width, height);
                    fill(ui, frame.expand(3.), 10, INK);
                    picture(ui, frame, img, 8);
                    border(ui, frame, 8, LINE);
                }
            }
            return;
        }
        // Let fast scrubbing settle. Only the current bucket can enter the
        // queue, and only after the previous network request has completed.
        if !self.busy
            && let Some(tx) = &self.requests
        {
            let delay = Duration::from_millis(90).saturating_sub(hover.1.elapsed());
            if delay.is_zero() {
                self.busy = tx.try_send(ms).is_ok();
            } else {
                ctx.request_repaint_after(delay);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plex_chapters_are_sorted_unique_and_confined_to_this_title() {
        let item = json!({"duration":90000, "Chapter":[
            {"tag":"The meeting","startTimeOffset":"34000","thumb":"/library/metadata/4/chapter/1"},
            {"startTimeOffset":0,"thumb":"https://external.invalid/no"},
            {"startTimeOffset":34000}, {"startTimeOffset":90000}, {"title":"No time"}
        ]});
        let m = Markers {
            chapters: chapters(&item),
            ..Default::default()
        };
        assert_eq!(m.count(), 2);
        assert_eq!(m.chapter_at(33.9), Some("Chapter 1"));
        assert_eq!(m.chapter_at(34.0), Some("The meeting"));
        assert_eq!(m.chapters[0].thumb, "");
        assert_eq!(m.chapters[1].thumb, "/library/metadata/4/chapter/1");
    }

    #[test]
    fn automatic_skipping_is_optional_and_respects_mid_credit_scenes_and_rewinds() {
        let markers = cues(&json!({"Marker":[
            {"type":"intro","startTimeOffset":1000,"endTimeOffset":9000},
            {"type":"credits","startTimeOffset":12000,"endTimeOffset":16000},
            {"type":"credits","startTimeOffset":21000,"endTimeOffset":29000}
        ]}));
        let mut used = vec![];
        let mut options = cinema::Options::default();
        assert_eq!(auto_target(&markers[0], options, &mut used), None);
        options.intro = true;
        assert_eq!(auto_target(&markers[0], options, &mut used), Some(9000));
        assert_eq!(auto_target(&markers[0], options, &mut used), None);
        assert_eq!(auto_target(&markers[1], options, &mut used), None);
        options.credits = true;
        assert_eq!(auto_target(&markers[1], options, &mut used), Some(16000));
        assert_eq!(auto_target(&markers[2], options, &mut used), Some(29000));
    }

    #[test]
    fn distinguishes_no_index_from_metadata_failure() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut m = Markers {
            replies: Some(rx),
            ..Default::default()
        };
        assert_eq!(m.preview_status(), "Checking with Plex…");
        tx.send(Reply::Loaded(vec![], vec![], false, 0)).unwrap();
        drop(tx);
        let ctx = Context::default();
        m.receive(&ctx);
        m.receive(&ctx);
        assert_eq!(m.preview_status(), "No preview index for this file");
        assert_eq!(
            Markers::default().preview_status(),
            "Couldn’t check with Plex"
        );
    }

    #[test]
    fn keeps_plex_intro_and_separate_credits_in_milliseconds() {
        let item = json!({"Marker": [
            {"type":"intro", "startTimeOffset":"0", "endTimeOffset":91000},
            {"type":"credits", "startTimeOffset":600000, "endTimeOffset":650000, "final":false},
            {"type":"credits", "startTimeOffset":690000, "endTimeOffset":"700000", "final":true},
            {"type":"ad", "startTimeOffset":1, "endTimeOffset":2},
            {"type":"intro", "startTimeOffset":-1, "endTimeOffset":2},
            {"type":"credits", "startTimeOffset":20, "endTimeOffset":20},
            {"type":"intro", "endTimeOffset":20}
        ]});
        assert_eq!(
            cues(&item),
            vec![
                Cue {
                    label: "Skip Intro",
                    start: 0,
                    end: 91000
                },
                Cue {
                    label: "Skip Credits",
                    start: 600000,
                    end: 650000
                },
                Cue {
                    label: "Skip Credits",
                    start: 690000,
                    end: 700000
                },
            ]
        );
        assert!(cues(&Value::Null).is_empty());
    }

    #[test]
    fn only_requests_previews_for_the_selected_indexed_part() {
        let item = json!({"Media": [
            {"Part":[{"id":"12", "indexes":"hd"}]},
            {"Part":[{"id":13, "indexes":"hd, SD"}]}
        ]});
        assert_eq!(
            indexed_part(&item, "/library/parts/13/456/file.mp4"),
            Some(13)
        );
        assert_eq!(indexed_part(&item, "/library/parts/12/file.mkv"), None);
        assert_eq!(indexed_part(&item, "/library/parts/14/file.mkv"), None);
        assert_eq!(indexed_part(&item, "/library/parts/../other"), None);
    }

    #[test]
    fn two_second_buckets_never_request_the_frame_after_eof() {
        assert_eq!(bucket(0., 0), Some(0));
        assert_eq!(bucket(3.9, 0), Some(2000));
        assert_eq!(bucket(4., 4000), Some(2000));
        assert_eq!(bucket(4., 4001), Some(4000));
        assert_eq!(bucket(f64::NAN, 4000), None);
        assert_eq!(bucket(-1., 4000), None);
    }

    #[test]
    fn reads_markers_and_a_preview_from_the_same_server_and_forgets_both_on_stop() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        let serve = |path: &str, mime: &str, body: &[u8]| {
            let start = Instant::now();
            let mut client = loop {
                if let Ok((conn, _)) = socket.accept() {
                    break conn;
                }
                assert!(start.elapsed() < Duration::from_secs(3), "Expected {path}");
                std::thread::sleep(Duration::from_millis(5));
            };
            client.set_nonblocking(false).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut lines = BufReader::new(&client).lines().map(|line| line.unwrap());
            assert_eq!(lines.next().unwrap(), format!("GET {path} HTTP/1.1"));
            let headers = lines
                .take_while(|line| !line.is_empty())
                .collect::<Vec<_>>();
            assert!(
                headers
                    .iter()
                    .any(|line| line.eq_ignore_ascii_case("x-plex-token: dummy"))
            );
            write!(client, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
            client.write_all(body).unwrap();
        };
        let server = Server {
            name: "test".into(),
            base: format!("http://{}", socket.local_addr().unwrap()),
            id: "test".into(),
            token: "dummy".into(),
        };
        let response = json!({"MediaContainer":{"Metadata":[{
            "ratingKey":"71","type":"episode","duration":120000,
            "Marker":[{"type":"intro","startTimeOffset":1000,"endTimeOffset":9000}],
            "Chapter":[{"tag":"Opening","startTimeOffset":0,"thumb":"/library/metadata/71/chapter/0"}],
            "Media":[{"Part":[{"key":"/library/parts/99/file.mkv","id":99,"indexes":"sd"}]}]
        }]}});
        let title = plex::parse(&response["MediaContainer"]["Metadata"][0]);
        let ctx = Context::default();
        let mut markers = Markers::default();
        markers.begin(Some(&server), Some(&title), &ctx);
        serve(
            "/library/metadata/71?includeMarkers=1&includeChapters=1",
            "application/json",
            response.to_string().as_bytes(),
        );
        let wait = |m: &mut Markers| {
            let start = Instant::now();
            while m.cues.is_empty() || m.busy {
                m.receive(&ctx);
                assert!(start.elapsed() < Duration::from_secs(3), "Missing reply");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut markers);
        assert_eq!(markers.cues[0].end, 9000);
        assert_eq!(markers.chapter_at(0.), Some("Opening"));
        assert!(markers.indexed);
        assert_eq!(markers.preview_status(), "Plex preview index available");
        markers.requests.as_ref().unwrap().try_send(6000).unwrap();
        markers.busy = true;
        serve(
            "/library/parts/99/indexes/sd/6000",
            "image/png",
            include_bytes!("../assets/brand.png"),
        );
        wait(&mut markers);
        let (ms, preview) = &markers.cache[0];
        assert_eq!(*ms, 6000);
        let [w, h] = preview.as_ref().unwrap().size();
        assert!(w <= 320 && h <= 180);
        markers.begin(None, None, &ctx);
        assert!(markers.cache.is_empty() && markers.cues.is_empty() && markers.requests.is_none());
    }
}
