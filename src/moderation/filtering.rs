use ::moderation::models::Models;
use crate::design_system::Task;
use crate::design_system::{MediaProgress, MediaProgressWeak};
use crate::messages::{MessageContent, Photo, Sticker, VideoClip};
use image::RgbaImage;
use prism::air::Id;
use prism::hardware::{Data, Image, Media, Model, ModelLoader};
use tract_onnx::prelude::*;
use futures::{FutureExt, future::{BoxFuture, Shared}};

use std::{
    collections::{HashMap, HashSet}, fmt, io::Cursor, sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type PendingMediaCheck = Shared<BoxFuture<'static, Result<bool, String>>>;

/// Reusable local media checks. Nothing is uploaded to a classifier.
/// Image models detect sexual imagery and graphic gore, not every kind of harm.
#[derive(Clone)]
pub struct LocalFilter {
    cache_namespace: Arc<str>,
    model: Arc<Mutex<Option<MediaModels>>>,
    revision: Arc<Mutex<Option<Id>>>,
    results: Arc<Mutex<HashMap<String, bool>>>,
    pending: Arc<Mutex<HashMap<String, PendingMediaCheck>>>,
    progress: Arc<Mutex<HashMap<String, MediaProgressWeak>>>,
    loader: Option<ModelLoader>,
}

struct MediaModels {
    sexual: MediaModel,
    gore: MediaModel,
}

enum MediaModel {
    Native(Model),
    Cpu(Box<TypedRunnableModel<TypedModel>>),
}

impl MediaModel {
    fn run(&self, shape: &[usize], values: &[f32]) -> Result<Vec<f32>, String> {
        match self {
            Self::Native(model) => model.predict("image", shape, values, "scores"),
            Self::Cpu(model) => {
                let input = Tensor::from_shape(shape, values).map_err(|_| LocalFilter::unreadable())?;
                let output = model.run(tvec!(input.into())).map_err(|_| LocalFilter::unreadable())?;
                let scores = output.first().ok_or_else(LocalFilter::unreadable)?
                    .to_array_view::<f32>().map_err(|_| LocalFilter::unreadable())?;
                Ok(scores.iter().copied().collect())
            }
        }
    }
}

impl fmt::Debug for LocalFilter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("LocalFilter")
    }
}

impl LocalFilter {
    /// Use a stable application namespace so saved verdicts survive app updates.
    /// Only media fingerprints and verdicts are stored; media stays on-device.
    pub fn new(hardware: &prism::hardware::Hardware, cache_namespace: impl Into<String>) -> Self {
        let filter = Self {
            cache_namespace: Arc::from(cache_namespace.into()),
            model: Arc::default(), revision: Arc::default(), results: Arc::default(),
            pending: Arc::default(), progress: Arc::default(), loader: hardware.model_loader(),
        };
        if filter.loader.is_some() {
            let warm = filter.clone();
            // Preparing the native models must not delay opening the app or
            // consume the first photo's UI frame. Core ML caches compilation.
            Task::spawn(move || warm.warm());
        }
        filter
    }

    fn warm(&self) -> Result<(), String> {
        let mut stored = self.model.lock().map_err(|_| Self::interrupted())?;
        if stored.is_none() {*stored = Some(self.load_model()?);}
        Ok(())
    }

    /// Only a positive model result requests a warning. A failed download or
    /// unsupported format is not evidence that an ordinary image is explicit.
    pub fn check_received(
        &self, ctx: &mut crate::Context, theme: &crate::Theme, body: &MessageContent,
    ) -> Option<crate::messaging::MediaCheck> {
        let prepared = self.prepare_received(ctx, theme, body)?;
        Some(Box::pin(async move {
            match prepared.await {
                crate::messaging::PreparedMediaCheck::Ready(flagged) => flagged,
                crate::messaging::PreparedMediaCheck::Scan(check) => check.await,
                crate::messaging::PreparedMediaCheck::Progressive {check, ..} => check.await,
            }
        }))
    }

    pub fn prepare_received(
        &self, ctx: &mut crate::Context, theme: &crate::Theme, body: &MessageContent,
    ) -> Option<crate::messaging::MediaPreparation> {
        if matches!(body, MessageContent::Text(_) | MessageContent::System(_)) {return None;}
        let video_bytes = match body {
            MessageContent::Video(video) => VideoClip::find(ctx, video.clip),
            _ => None,
        };
        let (filter, theme, body) = (self.clone(), theme.clone(), body.clone());
        let hardware = ctx.hardware.clone();
        Some(Box::pin(async move {
            use crate::messaging::PreparedMediaCheck;
            let prepared = match body {
                MessageContent::Photo(photo) => ScanMedia::Photo(photo),
                MessageContent::Sticker(sticker) => ScanMedia::Sticker(sticker),
                MessageContent::Gif(gif) => match theme.gif_bytes(&gif).await {
                    Ok(bytes) => ScanMedia::Gif(bytes),
                    Err(_) => return PreparedMediaCheck::Ready(false),
                },
                MessageContent::Video(video) => ScanMedia::Video {poster: video.poster, bytes: video_bytes},
                _ => return PreparedMediaCheck::Ready(false),
            };
            // Hash on a worker; only the tiny verdict enters the device cache.
            // No AirName, room, media bytes, or viewing choice is stored here.
            let Ok((key, prepared)) = filter.identify(prepared).await else {
                return PreparedMediaCheck::Ready(false);
            };
            if let Some(flagged) = filter.cached(&key, &hardware) {
                if !flagged && prepared.animated() {
                    // Bind cached playback to the exact verified bytes, too;
                    // a second URL download may not return the same GIF.
                    let progress = MediaProgress::new();
                    let source = Task::spawn(move || prepared.video()).next().await;
                    match source {
                        Some(Ok(source)) => {progress.set_source(Arc::new(source)); progress.finish(false);}
                        _ => progress.fail(),
                    }
                    return PreparedMediaCheck::Progressive {check: Box::pin(async {false}), progress};
                }
                return PreparedMediaCheck::Ready(flagged);
            }
            let progress = prepared.animated().then(|| filter.progress(&key));
            let checking = progress.clone();
            let check = Box::pin(async move {
                filter.scan_cached(key, prepared, hardware, checking).await.unwrap_or(false)
            });
            match progress {
                Some(progress) => PreparedMediaCheck::Progressive {check, progress},
                None => PreparedMediaCheck::Scan(check),
            }
        }))
    }

    async fn identify(&self, media: ScanMedia) -> Result<(String, ScanMedia), String> {
        let filter = self.clone();
        Task::spawn(move || filter.cache_key(&media).map(|key| (key, media)))
            .next().await.ok_or_else(Self::interrupted)?
    }

    fn cached(&self, key: &str, hardware: &prism::hardware::Hardware) -> Option<bool> {
        if let Some(flagged) = self.results.lock().ok()?.get(key) {return Some(*flagged);}
        let Some(Data::Text(value)) = hardware.get_cache(key) else {return None;};
        let flagged = match value.as_str() {"clear" => false, "flagged" => true, _ => return None};
        self.remember(key, flagged);
        Some(flagged)
    }

    fn remember(&self, key: &str, flagged: bool) {
        if let Ok(mut results) = self.results.lock() {
            // Disk remains authoritative when an older in-memory entry is evicted.
            if results.len() >= 1_024 {results.clear();}
            results.insert(key.to_owned(), flagged);
        }
    }

    fn progress(&self, key: &str) -> MediaProgress {
        let mut progress = self.progress.lock().unwrap();
        progress.retain(|_, handle| handle.upgrade().is_some());
        if let Some(current) = progress.get(key).and_then(MediaProgressWeak::upgrade) {
            let state = current.snapshot();
            if !state.failed {return current;}
        }
        let current = MediaProgress::new();
        progress.insert(key.to_owned(), current.downgrade());
        current
    }

    async fn scan_cached(&self, key: String, media: ScanMedia, hardware: prism::hardware::Hardware, progress: Option<MediaProgress>) -> Result<bool, String> {
        // Recheck after queueing: another view may have
        // completed this exact content while it was waiting for the scanner.
        if let Some(flagged) = self.cached(&key, &hardware) {
            if let Some(progress) = progress {progress.finish(flagged);}
            return Ok(flagged);
        }
        let observing = progress.clone();
        let shared = {
            let mut pending = self.pending.lock().map_err(|_| Self::interrupted())?;
            pending.entry(key.clone()).or_insert_with(|| {
                let filter = self.clone();
                let mut task = Task::spawn(move || {
                    let result = match &progress {
                        Some(progress) => filter.check_media_progress(vec![media], Some(progress)),
                        None => filter.check_media(vec![media]),
                    };
                    if let Some(progress) = progress {
                        match &result {Ok(flagged) => progress.finish(*flagged), Err(_) => progress.fail()}
                    }
                    result
                });
                async move {task.next().await.ok_or_else(Self::interrupted)?}.boxed().shared()
            }).clone()
        };
        let result = shared.clone().await;
        // A joined worker may belong to a just-failed earlier attempt. Resolve
        // this observer too instead of leaving its preview pending forever.
        if let Some(progress) = observing {
            match &result {Ok(flagged) => progress.finish(*flagged), Err(_) => progress.fail()}
        }
        if let Ok(flagged) = &result {
            self.remember(&key, *flagged);
            let verdict = if *flagged {"flagged"} else {"clear"};
            let _ = hardware.set_cache(&key, &Data::Text(verdict.into()));
        }
        // Errors are retryable; never persist an incomplete scan as clear.
        let mut pending = self.pending.lock().map_err(|_| Self::interrupted())?;
        if pending.get(&key).is_some_and(|check| Shared::ptr_eq(check, &shared)) {
            pending.remove(&key);
        }
        result
    }

    fn cache_key(&self, media: &ScanMedia) -> Result<String, String> {
        let revision = {
            let mut revision = self.revision.lock().map_err(|_| Self::interrupted())?;
            // Change this policy revision when thresholds or preprocessing
            // change. UI edits and unrelated dependency updates must not erase
            // completed checks. Model changes invalidate results automatically.
            *revision.get_or_insert_with(|| Id::hash(&(
                Models::fingerprints(),
                "rgb224-triangle-alpha-black-white-media-decoder-sexual-0.60-suggestive-0.85-gore-0.65-v3",
            )))
        };
        Ok(format!("{}.{revision}.{}", self.cache_namespace, media.cache_id()))
    }

    fn check_media(&self, attachments: Vec<ScanMedia>) -> Result<bool, String> {
        self.check_media_progress(attachments, None)
    }

    fn check_media_progress(&self, attachments: Vec<ScanMedia>, progress: Option<&MediaProgress>) -> Result<bool, String> {
        let mut stored = self.model.lock().map_err(|_| Self::interrupted())?;
        if stored.is_none() {*stored = Some(self.load_model()?);}
        let model = stored.as_ref().ok_or_else(Self::interrupted)?;
        let mut budget = ScanBudget {started: Instant::now(), frames: 0, bytes: 0, seen: HashSet::new()};
        for attachment in attachments {
            budget.next()?;
            let flagged = match attachment {
                ScanMedia::Photo(photo) => {
                    budget.bytes(photo.jpeg().len())?;
                    Self::check_image(model, &photo.image(), &mut budget)?
                }
                ScanMedia::Sticker(sticker) => {
                    budget.bytes(sticker.bytes().len())?;
                    Self::check_sticker(model, sticker.bytes(), &sticker.image(), &mut budget, progress)?
                }
                ScanMedia::Video {poster, bytes} => {
                    if Self::check_image(model, &poster.image(), &mut budget)? {return Ok(true);}
                    if let Some(bytes) = bytes {
                        budget.bytes(bytes.len())?;
                        Self::check_video(model, bytes, &mut budget, progress)?
                    } else {false}
                }
                ScanMedia::Gif(bytes) => {
                    budget.bytes(bytes.len())?;
                    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
                        || bytes.get(4..8) == Some(b"ftyp") {
                        Self::check_video(model, bytes, &mut budget, progress)?
                    } else {
                        return Err("This GIF's format cannot be checked. Choose another GIF.".into());
                    }
                }
            };
            if flagged {return Ok(true);}
        }
        budget.next()?;
        Ok(false)
    }

    fn load_model(&self) -> Result<MediaModels, String> {
        if let Some(loader) = &self.loader {
            let native = loader.load("sexual.mlpackage", Models::native_sexual_files())
                .and_then(|sexual| loader.load("gore.mlpackage", Models::native_gore_files())
                    .map(|gore| MediaModels {sexual: MediaModel::Native(sexual), gore: MediaModel::Native(gore)}));
            match native {
                Ok(models) => {
                    // Core ML specializes for this device on its first prediction.
                    // Warm both models on this worker before any real media scan.
                    let warm = models.sexual.run(&[1, 224, 224, 3], &vec![0.5; 224 * 224 * 3])
                        .and_then(|_| models.gore.run(&[1, 3, 224, 224], &vec![127.5; 224 * 224 * 3]));
                    match warm {
                        Ok(_) => return Ok(models),
                        Err(error) => eprintln!("Native media checker could not warm up; using CPU: {error}"),
                    }
                },
                Err(error) => eprintln!("Native media checker unavailable; using CPU: {error}"),
            }
        }
        Ok(MediaModels {
            sexual: MediaModel::Cpu(Box::new(Self::load_sexual_model()?)),
            gore: MediaModel::Cpu(Box::new(Self::load_gore_model()?)),
        })
    }

    fn load_sexual_model() -> Result<TypedRunnableModel<TypedModel>, String> {
        // MobileNet v2 140/224 from GantMan, converted by Fyko. Its five output
        // classes and RGB / 255 preprocessing follow the nsfw reference adapter.
        // Provenance, digest and license notices are in moderation/model-NOTICE.txt.
        let bytes = Models::sexual_onnx();
        tract_onnx::onnx().model_for_read(&mut Cursor::new(bytes))
            .and_then(|model| model.with_input_fact(0, f32::fact([1, 224, 224, 3]).into()))
            .and_then(|model| model.into_optimized())
            .and_then(|model| model.into_runnable())
            .map_err(|_| "Media checking is unavailable. Restart the app and try again.".to_string())
    }

    fn load_gore_model() -> Result<TypedRunnableModel<TypedModel>, String> {
        // Pinned SwiftFormer XS safety model. Its ONNX graph includes ImageNet
        // normalization and softmax; input is RGB 0..255, NCHW, not RGB / 255.
        // Concretize its named batch dimension throughout the graph, including
        // intermediate facts, before optimization. We scan one frame at a time.
        let bytes = Models::gore_onnx();
        tract_onnx::onnx().model_for_read(&mut Cursor::new(bytes))
            .and_then(|model| {
                let values = SymbolValues::default().with(&model.symbols.sym("batch_size"), 1);
                model.into_typed()?.concretize_dims(&values)
            })
            .and_then(|model| model.into_optimized())
            .and_then(|model| model.into_runnable())
            .map_err(|_| "Media checking is unavailable. Restart the app and try again.".to_string())
    }

    fn check_image(model: &MediaModels, image: &Image, budget: &mut ScanBudget) -> Result<bool, String> {
        let (width, height) = image.dimensions;
        Self::dimensions(width, height)?;
        let image = RgbaImage::from_raw(width, height, image.as_ref().to_vec())
            .ok_or_else(Self::unreadable)?;
        Self::check_pixels(model, &image, budget)
    }

    fn check_pixels(model: &MediaModels, pixels: &RgbaImage, budget: &mut ScanBudget) -> Result<bool, String> {
        Self::dimensions(pixels.width(), pixels.height())?;
        budget.frame()?;
        let resized = image::imageops::resize(pixels, 224, 224, image::imageops::FilterType::Triangle);
        // Identical model inputs share one verdict within an animation, even
        // when the source repeats a frame. Every distinct frame is still checked.
        if !budget.seen.insert(Id::hash(resized.as_raw())) {return Ok(false);}
        let transparent = resized.pixels().any(|pixel| pixel[3] != 255);
        // Check both light and dark compositing for transparent stickers/GIFs;
        // ignoring alpha could miss imagery visible on one app background.
        for background in [0.0, 255.0].into_iter().take(if transparent {2} else {1}) {
            budget.next()?;
            let input = tract_ndarray::Array4::from_shape_fn(
                (1, 224, 224, 3), |(_, y, x, channel)| {
                    let pixel = resized[(x as u32, y as u32)];
                    let alpha = pixel[3] as f32 / 255.0;
                    (pixel[channel] as f32 * alpha + background * (1.0 - alpha)) / 255.0
                },
            );
            let scores = model.sexual.run(&[1, 224, 224, 3], input.as_slice().ok_or_else(Self::unreadable)?)?;
            if scores.len() != 5 || scores.iter().any(|score| !score.is_finite() || !(0.0..=1.0).contains(score)) {
                return Err(Self::unreadable());
            }
            // [drawing, hentai, neutral, pornography, sexually suggestive].
            // These are conservative product thresholds, not a claim that the
            // model recognizes every illegal image, threat, or form of abuse.
            if scores[1] + scores[3] >= 0.60 || scores[4] >= 0.85 {
                return Ok(true);
            }
            budget.next()?;
            let input = tract_ndarray::Array4::from_shape_fn(
                (1, 3, 224, 224), |(_, channel, y, x)| {
                    let pixel = resized[(x as u32, y as u32)];
                    let alpha = pixel[3] as f32 / 255.0;
                    pixel[channel] as f32 * alpha + background * (1.0 - alpha)
                },
            );
            let scores = model.gore.run(&[1, 3, 224, 224], input.as_slice().ok_or_else(Self::unreadable)?)?;
            if Self::gore_flag(&scores)? {return Ok(true);}
        }
        budget.next()?;
        Ok(false)
    }

    fn gore_flag(scores: &[f32]) -> Result<bool, String> {
        if scores.len() != 3 || scores.iter().any(|score| !score.is_finite() || !(0.0..=1.0).contains(score))
            || (scores.iter().sum::<f32>() - 1.0).abs() > 0.01 {
            return Err(Self::unreadable());
        }
        // [NSFL (gore), NSFW, SFW]. Use only NSFL from this model so adding it
        // does not change the existing sexual-content thresholds. This initial
        // product threshold is not a calibrated guarantee of detection accuracy.
        Ok(scores[0] >= 0.65)
    }

    fn check_sticker(model: &MediaModels, bytes: &[u8], image: &Image, budget: &mut ScanBudget, progress: Option<&MediaProgress>) -> Result<bool, String> {
        // Imported stickers retain their original bytes. Their cached Image is
        // only the first frame, so never approve an animation from that alone.
        match image::guess_format(bytes).map_err(|_| Self::unreadable())? {
            image::ImageFormat::Gif => return Self::check_video(model, Arc::from(bytes), budget, progress),
            image::ImageFormat::Png => {
                let decoder = image::codecs::png::PngDecoder::new(Cursor::new(bytes))
                    .map_err(|_| Self::unreadable())?;
                if decoder.is_apng().map_err(|_| Self::unreadable())? {
                    return Err("This animated sticker's format cannot be fully checked. Choose a still sticker or a GIF.".into());
                }
            }
            image::ImageFormat::WebP => {
                let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
                    .map_err(|_| Self::unreadable())?;
                if decoder.has_animation() {
                    return Err("This animated sticker's format cannot be fully checked. Choose a still sticker or a GIF.".into());
                }
            }
            image::ImageFormat::Jpeg => {},
            _ => return Err("This sticker's format cannot be checked. Choose another sticker.".into()),
        }
        Self::check_image(model, image, budget)
    }

    fn check_video(model: &MediaModels, bytes: Arc<[u8]>, budget: &mut ScanBudget, progress: Option<&MediaProgress>) -> Result<bool, String> {
        let media = Media::read(Cursor::new(bytes)).map_err(|_| Self::unreadable())?;
        let (width, height) = media.video.dimensions().ok_or_else(Self::unreadable)?;
        Self::dimensions(width, height)?;
        let duration = media.video.duration();
        if duration.is_zero() {return Err(Self::unreadable());}
        if duration > Duration::from_secs(120) {return Err(ScanBudget::too_long());}
        // Playback follows this exact immutable source and its timestamps.
        // The UI only renders frames within the approved prefix.
        let video = Arc::new(media.video);
        if let Some(progress) = progress {progress.set_source(video.clone());}
        let mut cursor = video.cursor();
        let mut position = Duration::ZERO;
        while position < duration {
            budget.next()?;
            cursor.seek(position);
            let frame = cursor.video().ok_or_else(Self::unreadable)?;
            if frame.corrupted || frame.duration.is_zero() {return Err(Self::unreadable());}
            let end = frame.timestamp.checked_add(frame.duration).ok_or_else(Self::unreadable)?;
            if end <= position {return Err(Self::unreadable());}
            if Self::check_image(model, &frame.image, budget)? {return Ok(true);}
            position = end;
            if let Some(progress) = progress {progress.approve(end);}
        }
        // Every decoded visual frame is checked; audio/speech is not classified.
        // Never allow a sampled or unscanned tail when a budget is exhausted.
        budget.next()?;
        Ok(false)
    }

    fn dimensions(width: u32, height: u32) -> Result<(), String> {
        if width == 0 || height == 0 {return Err(Self::unreadable());}
        if u64::from(width) * u64::from(height) > 20_000_000 {
            return Err("This media is too large to check. Choose a smaller image or video.".into());
        }
        Ok(())
    }

    fn unreadable() -> String {
        "This media could not be fully checked. Try another file or remove it before sending.".into()
    }

    fn interrupted() -> String {
        "The content check could not finish. Please try again.".into()
    }
}

enum ScanMedia {
    Photo(Photo),
    Sticker(Sticker),
    Gif(Arc<[u8]>),
    Video {poster: Photo, bytes: Option<Arc<[u8]>>},
}

impl ScanMedia {
    fn video(&self) -> Result<prism::hardware::Video, String> {
        let bytes = match self {
            Self::Gif(bytes) | Self::Video {bytes: Some(bytes), ..} => bytes.clone(),
            Self::Sticker(sticker) => Arc::from(sticker.bytes()),
            _ => return Err(LocalFilter::unreadable()),
        };
        Media::read(Cursor::new(bytes)).map(|media| media.video).map_err(|_| LocalFilter::unreadable())
    }

    fn animated(&self) -> bool {
        match self {
            Self::Gif(_) | Self::Video {bytes: Some(_), ..} => true,
            Self::Sticker(sticker) => sticker.bytes().starts_with(b"GIF87a") || sticker.bytes().starts_with(b"GIF89a"),
            _ => false,
        }
    }

    fn cache_id(&self) -> Id {
        match self {
            Self::Photo(photo) => Id::hash(&("photo", photo.jpeg())),
            Self::Sticker(sticker) => Id::hash(&("sticker", sticker.bytes())),
            // Hash fetched bytes, never the URL: remote GIF content can change.
            Self::Gif(bytes) => Id::hash(&("gif", bytes.as_ref())),
            // None is a poster-only check, distinct from every complete clip.
            Self::Video {poster, bytes} => Id::hash(&("video", poster.jpeg(), bytes.as_deref())),
        }
    }


}

struct ScanBudget {
    started: Instant,
    frames: usize,
    bytes: usize,
    seen: HashSet<Id>,
}

impl ScanBudget {
    fn next(&self) -> Result<(), String> {
        if self.started.elapsed() > Duration::from_secs(60) {Err(Self::too_long())} else {Ok(())}
    }

    fn frame(&mut self) -> Result<(), String> {
        self.frames += 1;
        if self.frames > 1_800 {return Err(Self::too_long());}
        self.next()
    }

    fn bytes(&mut self, bytes: usize) -> Result<(), String> {
        self.bytes = self.bytes.saturating_add(bytes);
        if bytes > 64 * 1024 * 1024 || self.bytes > 128 * 1024 * 1024 {
            return Err("These attachments are too large to check. Send smaller files or fewer attachments.".into());
        }
        self.next()
    }

    fn too_long() -> String {
        "This media takes too long to check. Use a shorter clip or remove it before sending.".into()
    }
}
