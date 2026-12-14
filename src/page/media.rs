use prism::Context;
use prism::events::{
    ChangeHandler, ChildEvent, DynEvent, Event, Timer, WindowEvent,
};
use prism::hardware::{Camera, Image, VideoFrame};
use ptsd::navigation::NavigationEvent;
use uuid::Uuid;

use std::{cell::RefCell, future::Future, pin::Pin, rc::Rc, time::Duration};

use crate::design_system::{CameraView, Photo, Theme};

type PhotoEncoding = Rc<RefCell<Option<tokio::sync::oneshot::Receiver<Option<Photo>>>>>;

pub trait PhotoCaptured: dyn_clone::DynClone {
    fn captured(&mut self, ctx: &mut Context, photo: Photo);
}
impl<F: FnMut(&mut Context, Photo) + Clone> PhotoCaptured for F {
    fn captured(&mut self, ctx: &mut Context, photo: Photo) {self(ctx, photo);}
}
dyn_clone::clone_trait_object!(PhotoCaptured);
impl std::fmt::Debug for dyn PhotoCaptured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PhotoCaptured")
    }
}

#[derive(Debug, Clone)]
pub struct CameraCapture {
    view: CameraView,
    camera: Option<Camera>,
    latest: Option<Image>,
    encoding: Option<PhotoEncoding>,
    start: Timer,
    token: Uuid,
    theme: Theme,
    on_capture: Box<dyn PhotoCaptured>,
    failed: bool,
    focused: bool,
    finished: bool,

}

impl CameraCapture {
    pub fn new(theme: &Theme, on_capture: Box<dyn PhotoCaptured>) -> Self {
        let token = Uuid::new_v4();
        CameraCapture {
            view: theme.camera_view(true, Box::new(move |ctx: &mut Context, _: &Theme| {
                ctx.emit(CapturePhoto(token));
            })),
            camera: None, latest: None,
            encoding: None, start: Timer::new(Duration::ZERO),
            token, theme: theme.clone(), on_capture, failed: false, focused: true, finished: false,
        }
    }

    pub fn open(&mut self, ctx: &mut Context) {
        self.failed = false;
        self.latest = None;
        self.view.reset(&self.theme);
        match ctx.hardware.start_camera() {
            Ok(camera) => self.camera = Some(camera),
            Err(error) => self.error(&error),
        }
    }

    pub fn error(&mut self, message: &str) {
        self.camera = None;
        self.latest = None;
        self.failed = true;
        self.view.error(&self.theme, message, !self.focused);
    }

    pub fn on_start_changed(&mut self, ctx: &mut Context, _: ()) {
        if self.focused && !self.finished && self.encoding.is_none() {self.open(ctx);}
    }

    pub fn on_camera_changed(&mut self, _: &mut Context, frame: Option<VideoFrame>) {
        if !self.focused || self.finished || self.encoding.is_some() {return;}
        match frame {
            Some(frame) if !frame.corrupted
                && frame.image.dimensions.0 > 0 && frame.image.dimensions.1 > 0 => {
                self.view.preview(frame.image.clone());
                self.latest = Some(frame.image);
                self.view.disable(false);
            }
            Some(_) => {},
            None => {
                let error = self.camera.as_ref().and_then(Camera::error)
                    .unwrap_or_else(|| "The camera stopped. Please try again.".into());
                self.error(&error);
            }
        }
    }
}

impl CameraCapture {
    pub fn on_encoding_changed(&mut self, ctx: &mut Context, photo: Option<Photo>) {
        self.encoding = None;
        if self.finished {return;}
        match photo {
            Some(photo) => {
                self.finished = true;
                self.on_capture.captured(ctx, photo);
            }
            None => self.error("This photo could not be captured. Please try again."),
        }
    }

    pub fn on_window_event(&mut self, _: &mut Context, event: WindowEvent) -> Vec<Box<dyn DynEvent>> {
        if let WindowEvent::Focused(focused) = event {
            self.focused = focused;
            if !focused {
                self.camera = None;
                self.latest = None;
                self.start.cancel();
                self.view.disable(true);
            } else if !self.finished && self.encoding.is_none() && self.camera.is_none() {
                self.start.reset(Duration::ZERO);
            }
        }
        prism::events![event]
    }

    pub fn on_navigation_event(&mut self, _: &mut Context, event: NavigationEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(event, NavigationEvent::Pop | NavigationEvent::Root(_)
            | NavigationEvent::Reset | NavigationEvent::ResetWithFunction(_)) {
            self.camera = None;
            self.encoding = None;
            self.start.cancel();
            self.finished = true;
        }
        prism::events![event]
    }
}

impl crate::Controller for CameraCapture {
    fn view(&self) -> &dyn prism::drawable::Drawable {self.view.view()}
    fn view_mut(&mut self) -> &mut dyn prism::drawable::Drawable {self.view.view_mut()}
    fn expands(&self) -> bool {true}
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(value) = event.downcast_ref::<CapturePhoto>() {
            let event = *value;
            if event.0 != self.token || !self.focused || self.finished || self.encoding.is_some() {
                return vec![];
            }
            if self.failed {self.open(ctx);}
            else if let Some(image) = self.latest.take() {
                let zoom = self.view.zoom();
                self.camera = None;
                self.view.disable(true);
                let (sender, receiver) = tokio::sync::oneshot::channel();
                self.encoding = Some(Rc::new(RefCell::new(Some(receiver))));
                std::thread::spawn(move || {
                    let image = if zoom > 1.0 {
                        let (source_width, source_height) = image.dimensions;
                        let width = ((source_width as f32 / zoom).round() as u32).max(1);
                        let height = ((source_height as f32 / zoom).round() as u32).max(1);
                        let left = ((source_width - width) / 2) as usize;
                        let mut pixels = Vec::with_capacity(width as usize * height as usize);
                        for row in image.chunks_exact(source_width as usize)
                            .skip(((source_height - height) / 2) as usize).take(height as usize) {
                            pixels.extend_from_slice(&row[left..left + width as usize]);
                        }
                        Image::new((width, height), pixels)
                    } else {image};
                    let _ = sender.send(Photo::from_image(&image));
                });
            }
            return vec![];
        }
        if let Some(value) = event.downcast_ref::<WindowEvent>() {return self.on_window_event(ctx, *value);}
        if let Some(value) = event.downcast_ref::<NavigationEvent>() {return self.on_navigation_event(ctx, value.clone());}
        vec![event]
    }
    fn changed(&mut self) -> prism::events::ListenFuture<'_, dyn crate::Controller> {
        let mut waits: Vec<prism::events::ListenFuture<'_, dyn crate::Controller>> = vec![];
        let source = &mut self.start;
        waits.push(Box::pin(async move {
            let update = source.next().await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<CameraCapture>().unwrap().on_start_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let source = &mut self.camera;
        waits.push(Box::pin(async move {
            let update = (async {
                let Some(camera) = source else {return std::future::pending().await};
                let mut frame = camera.next().await?;
                // Use recent frames without letting a stalled preview monopolize the UI.
                for _ in 0..8 {
                    match ChangeHandler::ready(camera.next()) {
                        Some(Some(next)) => frame = next, _ => break,
                    }
                }
                Some(frame)
            }).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<CameraCapture>().unwrap().on_camera_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let source = &mut self.encoding;
        waits.push(Box::pin(async move {
            let update = (async {
                match source {
                    Some(receiver) => std::future::poll_fn(|ctx| {
                        let mut receiver = receiver.borrow_mut();
                        let Some(pending) = receiver.as_mut() else {return std::task::Poll::Pending;};
                        let result = Pin::new(pending).poll(ctx);
                        if result.is_ready() {*receiver = None;}
                        result
                    }).await.unwrap(),
                    None => std::future::pending().await,
                }
            }).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<CameraCapture>().unwrap().on_encoding_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let view = self.view.view_mut();
        waits.push(Box::pin(async move {
            let callback = prism::drawable::Drawable::changed(view).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.view_mut().as_any_mut(), ctx);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        Box::pin(prism::events::ChangeHandler::select(waits))
    }
}

#[derive(Debug, Clone, Copy)]
struct CapturePhoto(Uuid);
impl Event for CapturePhoto {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(*self);}
    }
}
