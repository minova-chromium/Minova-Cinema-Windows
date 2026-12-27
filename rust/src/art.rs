use crate::{
    design::texture,
    offline,
    plex::{self, Server},
};
use eframe::egui::{Color32, Context, TextureHandle};
use image::{
    ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::SystemTime,
};

type Key = (String, u32);
type Job = (Key, Option<u64>);
type Loaded = (Key, Option<image::RgbaImage>, Option<Color32>);
// Sample on the decoder thread. A 1920-wide backdrop costs at most 2304 samples.
fn tint(image: &image::RgbaImage) -> Option<Color32> {
    let mut rgb = [0u64; 3];
    let mut total = 0u64;
    for y in (0..image.height()).step_by(image.height().div_ceil(48).max(1) as usize) {
        for x in (0..image.width()).step_by(image.width().div_ceil(48).max(1) as usize) {
            let [r, g, b, a] = image.get_pixel(x, y).0;
            let high = r.max(g).max(b);
            let low = r.min(g).min(b);
            if a < 160 || high < 35 || low > 220 {
                continue;
            }
            let weight = u64::from(high - low) + 12;
            for (dest, c) in rgb.iter_mut().zip([r, g, b]) {
                *dest += u64::from(c) * weight;
            }
            total += weight;
        }
    }
    if total == 0 {
        return None;
    }
    let [r, g, b] = rgb.map(|sum| (sum / total) as u8);
    Some(Color32::from_rgb(r, g, b))
}

pub struct Art {
    sender: mpsc::SyncSender<Job>,
    results: mpsc::Receiver<Loaded>,
    waiting: HashSet<Key>,
    images: HashMap<Key, (Option<TextureHandle>, u64)>,
    colors: HashMap<Key, Color32>,
    prefetch: Option<Arc<AtomicBool>>,
    stamp: u64,
    cache: Arc<Cache>,
}
impl Drop for Art {
    fn drop(&mut self) {
        self.stop_prefetch();
    }
}
impl Art {
    pub fn new(server: Server, ctx: Context, enabled: bool) -> Self {
        let cache = Arc::new(Cache::new(
            plex::dir()
                .join("artwork")
                .join(offline::artwork_scope(&server)),
            enabled,
        ));
        let disk = cache.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            disk.with_index(|i| {
                if enabled {
                    i.trim(MAX_BYTES)
                }
            });
            repaint.request_repaint();
        });
        let (sender, rx) = mpsc::sync_channel::<Job>(24);
        let (tx, results) = mpsc::sync_channel::<Loaded>(8);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let (rx, tx, server, ctx) = (rx.clone(), tx.clone(), server.clone(), ctx.clone());
            let disk = cache.clone();
            std::thread::spawn(move || {
                loop {
                    let job = rx.lock().unwrap().recv();
                    let Ok((key, ticket)) = job else { return };
                    let image = ticket.and_then(|t| disk.read(&key, t)).or_else(|| {
                        let img = server.art(&key.0, key.1)?;
                        if let Some(t) = ticket {
                            disk.write(&key, &img, t);
                        }
                        Some(img)
                    });
                    let color = image.as_ref().and_then(tint);
                    if tx.send((key, image, color)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self {
            sender,
            results,
            waiting: HashSet::new(),
            images: HashMap::new(),
            colors: HashMap::new(),
            prefetch: None,
            stamp: 0,
            cache,
        }
    }
    pub fn set_cache(&mut self, enabled: bool) {
        self.stop_prefetch();
        self.cache.enabled.store(enabled, Ordering::Release);
        self.cache.generation.fetch_add(1, Ordering::AcqRel);
        if enabled {
            // Request visible artwork again so previously memory-only posters get saved.
            self.images.clear();
            self.colors.clear();
        }
    }

    pub fn stats(&self) -> Option<(usize, u64)> {
        *self.cache.stats.lock().unwrap()
    }

    pub fn clear_cache(&self, ctx: &Context) {
        self.stop_prefetch();
        let disk = self.cache.clone();
        let repaint = ctx.clone();
        disk.generation.fetch_add(1, Ordering::AcqRel);
        std::thread::spawn(move || {
            disk.with_index(|index| index.trim(0));
            repaint.request_repaint();
        });
    }

    pub fn accent(&self, path: &str) -> Option<Color32> {
        self.colors
            .iter()
            .filter(|((p, _), _)| p == path)
            .max_by_key(|((_, width), _)| *width)
            .map(|(_, c)| *c)
    }
    pub(super) fn stop_prefetch(&self) {
        if let Some(flag) = &self.prefetch {
            flag.store(false, Ordering::Release);
        }
    }
    pub(super) fn prefetching(&self) -> bool {
        self.prefetch
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }
    // One throttled worker. Never fills the foreground decoder queue or GPU cache.
    pub(super) fn prefetch(&mut self, s: Server, jobs: Vec<(String, u32)>, ctx: Context) {
        self.stop_prefetch();
        let Some(ticket) = self.cache.ticket() else {
            return;
        };
        let disk = self.cache.clone();
        let live = Arc::new(AtomicBool::new(true));
        self.prefetch = Some(live.clone());
        std::thread::spawn(move || {
            let mut failed = 0;
            for key in jobs {
                if !live.load(Ordering::Acquire) || disk.ticket() != Some(ticket) {
                    break;
                }
                if disk.with_index(|i| i.files.contains_key(&disk.dir.join(cache_name(&key)))) {
                    continue;
                }
                if let Some(image) = s.art(&key.0, key.1) {
                    if !live.load(Ordering::Acquire) {
                        break;
                    }
                    disk.write(&key, &image, ticket);
                    failed = 0;
                } else {
                    failed += 1;
                    if failed >= 5 {
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(180));
            }
            live.store(false, Ordering::Release);
            ctx.request_repaint();
        });
    }
    pub fn update(&mut self, ctx: &Context) {
        while let Ok((key, img, color)) = self.results.try_recv() {
            self.waiting.remove(&key);
            self.stamp += 1;
            if let Some(c) = color {
                self.colors.insert(key.clone(), c);
            }
            self.images
                .insert(key, (img.map(|v| texture(ctx, "Plex", v)), self.stamp));
            while self.images.len() > 96
                || self
                    .images
                    .values()
                    .map(|v| v.0.as_ref().map_or(0, TextureHandle::byte_size))
                    .sum::<usize>()
                    > 100 * 1024 * 1024
            {
                let key = self
                    .images
                    .iter()
                    .min_by_key(|(_, v)| v.1)
                    .unwrap()
                    .0
                    .clone();
                self.images.remove(&key);
                self.colors.remove(&key);
            }
        }
    }
    pub fn get(&mut self, path: &str, width: u32) -> Option<TextureHandle> {
        if path.is_empty() {
            return None;
        }
        let k = (path.to_string(), width);
        if let Some((img, last)) = self.images.get_mut(&k) {
            self.stamp += 1;
            *last = self.stamp;
            return img.clone();
        }
        if !self.waiting.contains(&k)
            && self
                .sender
                .try_send((k.clone(), self.cache.ticket()))
                .is_ok()
        {
            self.waiting.insert(k);
        }
        None
    }
}

const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_IMAGE: u64 = 16 * 1024 * 1024;

fn cache_name(key: &Key) -> String {
    format!("{}.png", offline::digest(&[&key.0, &key.1.to_string()]))
}

struct Cache {
    dir: PathBuf,
    enabled: AtomicBool,
    generation: AtomicU64,
    index: Mutex<Option<Index>>,
    // Stats are separate so a long scan or clear cannot block the UI.
    stats: Mutex<Option<(usize, u64)>>,
}

impl Cache {
    fn new(dir: PathBuf, enabled: bool) -> Self {
        Self {
            dir,
            enabled: AtomicBool::new(enabled),
            generation: AtomicU64::new(0),
            index: Mutex::new(None),
            stats: Mutex::new(None),
        }
    }
    fn ticket(&self) -> Option<u64> {
        self.enabled
            .load(Ordering::Acquire)
            .then(|| self.generation.load(Ordering::Acquire))
    }
    fn with_index<T>(&self, f: impl FnOnce(&mut Index) -> T) -> T {
        let mut guard = self.index.lock().unwrap();
        let index = guard.get_or_insert_with(|| Index::scan(&self.dir));
        let result = f(index);
        *self.stats.lock().unwrap() = Some((index.files.len(), index.bytes));
        result
    }

    fn read(&self, key: &Key, ticket: u64) -> Option<image::RgbaImage> {
        let path = self.dir.join(cache_name(key));
        let data = self.with_index(|index| {
            if self.ticket() != Some(ticket) {
                return None;
            }
            let entry = index.files.get_mut(&path)?;
            let info = fs::symlink_metadata(&path).ok()?;
            if !info.is_file() || info.len() > MAX_IMAGE {
                return None;
            }
            let file = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .or_else(|_| fs::File::open(&path))
                .ok()?;
            entry.1 = SystemTime::now();
            let _ = file.set_modified(entry.1);
            let mut bytes = Vec::new();
            file.take(MAX_IMAGE).read_to_end(&mut bytes).ok()?;
            Some(bytes)
        })?;
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(data), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(key.1);
        limits.max_image_height = Some(key.1.saturating_mul(2));
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        match reader.decode() {
            Ok(img) => Some(img.into_rgba8()),
            Err(_) => {
                self.with_index(|index| index.remove(&path));
                None
            }
        }
    }

    fn write(&self, key: &Key, image: &image::RgbaImage, ticket: u64) {
        if self.ticket() != Some(ticket) {
            return;
        }
        let mut data = Vec::new();
        // Re-encode pixels only. Never persist URLs, credentials or EXIF metadata.
        let encoder =
            PngEncoder::new_with_quality(&mut data, CompressionType::Fast, FilterType::Sub);
        if encoder
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgba8,
            )
            .is_err()
        {
            return;
        }
        let size = data.len() as u64;
        if size > MAX_IMAGE {
            return;
        }
        let path = self.dir.join(cache_name(key));
        self.with_index(|index| {
            if self.ticket() != Some(ticket)
                || index.files.contains_key(&path)
                || fs::create_dir_all(&self.dir).is_err()
            {
                return;
            }
            index.trim(MAX_BYTES - size);
            if index.bytes > MAX_BYTES - size {
                return;
            }
            let Ok(mut file) = fs::File::create_new(&path) else {
                return;
            };
            if file.write_all(&data).is_err() {
                drop(file);
                let _ = fs::remove_file(&path);
                return;
            }
            index.files.insert(path, (size, SystemTime::now()));
            index.bytes += size;
        });
    }
}

#[derive(Default)]
struct Index {
    files: HashMap<PathBuf, (u64, SystemTime)>,
    bytes: u64,
}

impl Index {
    fn scan(dir: &Path) -> Self {
        let mut index = Self::default();
        let Ok(entries) = fs::read_dir(dir) else {
            return index;
        };
        for file in entries.flatten() {
            let path = file.path();
            let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.len() != 64
                || !name.bytes().all(|v| v.is_ascii_hexdigit())
                || path.extension().and_then(|ext| ext.to_str()) != Some("png")
            {
                continue;
            }
            let Ok(metadata) = file.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            index.bytes += metadata.len();
            index.files.insert(
                path,
                (
                    metadata.len(),
                    metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ),
            );
        }
        index
    }

    fn remove(&mut self, path: &Path) {
        if let Err(e) = fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return;
        }
        if let Some((bytes, _)) = self.files.remove(path) {
            self.bytes -= bytes;
        }
    }

    fn trim(&mut self, target: u64) {
        if self.bytes <= target && target > 0 {
            return;
        }
        let mut order = self
            .files
            .iter()
            .map(|(p, (_, t))| (*t, p.clone()))
            .collect::<Vec<_>>();
        order.sort_unstable();
        for (_, path) in order {
            if self.bytes <= target && target > 0 {
                break;
            }
            self.remove(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accent_skips_letterbox_and_transparent_pixels() {
        let mut pixels = image::RgbaImage::new(4, 4);
        assert_eq!(tint(&pixels), None);
        pixels.put_pixel(0, 0, image::Rgba([1, 1, 1, 255]));
        pixels.put_pixel(2, 2, image::Rgba([28, 96, 189, 255]));
        assert_eq!(tint(&pixels), Some(Color32::from_rgb(28, 96, 189)));
    }
    #[test]
    fn cache_is_opt_in_lossless_scoped_and_clearable() {
        let mut id = [0; 16];
        getrandom::getrandom(&mut id).unwrap();
        let root =
            std::env::temp_dir().join(format!("minova-cache-{:032x}", u128::from_le_bytes(id)));
        let disk = Cache::new(root.clone(), false);
        let key = ("/library/test?private=value".to_owned(), 4);
        let pixels = image::RgbaImage::from_pixel(4, 6, image::Rgba([1, 17, 89, 255]));
        disk.write(&key, &pixels, 0);
        assert!(!root.exists());
        disk.enabled.store(true, Ordering::Release);
        disk.write(&key, &pixels, 0);
        assert_eq!(disk.read(&key, 0).unwrap(), pixels);
        assert_eq!(Index::scan(&root).files.len(), 1);
        assert!(!cache_name(&key).contains("private"));
        assert_ne!(cache_name(&key), cache_name(&(key.0.clone(), 5)));
        let untouched = root.join("other.png");
        fs::write(&untouched, b"unrelated").unwrap();
        disk.generation.fetch_add(1, Ordering::AcqRel);
        disk.with_index(|idx| idx.trim(0));
        disk.write(&key, &pixels, 0);
        assert!(disk.read(&key, 1).is_none());
        assert_eq!(*disk.stats.lock().unwrap(), Some((0, 0)));
        assert!(untouched.exists());
        fs::remove_file(untouched).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn trim_keeps_the_recent_entry() {
        let mut id = [0; 16];
        getrandom::getrandom(&mut id).unwrap();
        let root =
            std::env::temp_dir().join(format!("minova-evict-{:032x}", u128::from_le_bytes(id)));
        fs::create_dir(&root).unwrap();
        let old = root.join(cache_name(&("old".into(), 10)));
        let new = root.join(cache_name(&("new".into(), 10)));
        fs::write(&old, [1; 40]).unwrap();
        fs::write(&new, [2; 60]).unwrap();
        let mut index = Index::scan(&root);
        index.files.get_mut(&old).unwrap().1 = SystemTime::UNIX_EPOCH;
        index.trim(65);
        assert!(new.exists() && !old.exists());
        assert_eq!(index.bytes, 60);
        index.trim(0);
        fs::remove_dir(root).unwrap();
    }
}
