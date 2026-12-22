use air::{Contract, Id, Metadata, Name};
use air_live::Air;
use maverick_os::{Data, Format, Image, ImageFormat, Pixel};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use std::{hash::{Hash, Hasher}, io::Cursor, path::PathBuf, sync::{Arc, OnceLock}};

#[derive(Debug, Clone)]
pub struct Media {
    data: Arc<OnceLock<Option<Data>>>,
    bytes: Arc<OnceLock<Vec<u8>>>,
}

impl Contract for Media {
    type Message = ();
    type Init = (Id, Media);
    type Result = ();

    fn id() -> Id {Id::hash("Media.v1")}

    fn init((_, media): (Id, Media), _metadata: Metadata) -> Media {media}

    fn apply(&mut self, _message: (), _metadata: Metadata) {}
}

impl Serialize for Media {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self.bytes())
    }
}

impl<'de> Deserialize<'de> for Media {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Media, D::Error> {
        let bytes = Vec::<u8>::deserialize(deserializer)?;
        Media::from_bytes(bytes).ok_or_else(|| serde::de::Error::custom("invalid media bytes"))
    }
}

impl PartialEq for Media {
    fn eq(&self, other: &Media) -> bool {
        Arc::ptr_eq(&self.bytes, &other.bytes) || self.bytes() == other.bytes()
    }
}

impl Eq for Media {}

impl Hash for Media {
    fn hash<H: Hasher>(&self, state: &mut H) {self.bytes().hash(state);}
}

impl Media {
    fn prepare_image(image: &Image) -> Image {
        let (w, h) = image.dimensions;
        let scale = (1600.0 / w.max(h) as f32).min(1.0);
        let width = ((w as f32 * scale).round() as u32).max(1);
        let height = ((h as f32 * scale).round() as u32).max(1);
        if (width, height) == (w, h) && image.iter().all(|p| p.alpha == 255) {
            return image.clone();
        }
        let blend = |p: Pixel| {
            let a = p.alpha as u32;
            Pixel {
                red: ((p.red as u32 * a + 255 * (255 - a)) / 255) as u8,
                green: ((p.green as u32 * a + 255 * (255 - a)) / 255) as u8,
                blue: ((p.blue as u32 * a + 255 * (255 - a)) / 255) as u8,
                alpha: 255,
            }
        };
        if (width, height) == (w, h) {
            return Image::new((width, height), image.iter().copied().map(blend).collect());
        }
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        let x_scale = w.saturating_sub(1) as f32 / width.saturating_sub(1).max(1) as f32;
        let y_scale = h.saturating_sub(1) as f32 / height.saturating_sub(1).max(1) as f32;
        for y in 0..height {
            let sy = y as f32 * y_scale;
            let y0 = sy.floor() as u32;
            let y1 = (y0 + 1).min(h - 1);
            let wy = sy - y0 as f32;
            for x in 0..width {
                let sx = x as f32 * x_scale;
                let x0 = sx.floor() as u32;
                let x1 = (x0 + 1).min(w - 1);
                let wx = sx - x0 as f32;
                let sample = |px: u32, py: u32| blend(image[py as usize * w as usize + px as usize]);
                let (p00, p10) = (sample(x0, y0), sample(x1, y0));
                let (p01, p11) = (sample(x0, y1), sample(x1, y1));
                let lerp = |a: u8, b: u8, c: u8, d: u8| {
                    let top = a as f32 * (1.0 - wx) + b as f32 * wx;
                    let bot = c as f32 * (1.0 - wx) + d as f32 * wx;
                    (top * (1.0 - wy) + bot * wy).round() as u8
                };
                pixels.push(Pixel {
                    red: lerp(p00.red, p10.red, p01.red, p11.red),
                    green: lerp(p00.green, p10.green, p01.green, p11.green),
                    blue: lerp(p00.blue, p10.blue, p01.blue, p11.blue),
                    alpha: 255,
                });
            }
        }
        Image::new((width, height), pixels)
    }

    pub fn new(data: Data) -> Media {
        let data = match data {
            Data::Image(image) => Data::Image(Media::prepare_image(&image)),
            data => data,
        };
        Media {data: Arc::new(OnceLock::from(Some(data))), bytes: Arc::new(OnceLock::new())}
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.get_or_init(|| match self.data().unwrap() {
            Data::Text(text) => {
                let mut bytes = vec![0];
                bytes.extend(text.as_bytes());
                bytes
            }
            Data::Image(image) => {
                let mut bytes = vec![1];
                image.write(&mut bytes, ImageFormat::Jpeg).unwrap();
                bytes
            }
            Data::Media(media) => {
                let format = if media.video.dimensions().is_some() {
                    media.video.format()
                        .filter(|format| matches!(format, Format::Mp4_Mpeg4p2_Aac {..} | Format::Mp4_Mpeg4p2 {..}))
                        .unwrap_or(Format::Mp4_Mpeg4p2_Aac {bitrate: 2_000_000})
                } else {
                    Format::M4a_Aac
                };
                let mut bytes = vec![2];
                for chunk in media.encode(format).unwrap() {
                    bytes.extend(chunk.unwrap());
                }
                bytes
            }
            Data::File(path) => {
                let mut bytes = vec![3];
                bytes.extend(path.to_string_lossy().as_bytes());
                bytes
            }
        })
    }

    pub fn data(&self) -> Option<&Data> {
        self.data.get_or_init(|| {
            let (&tag, payload) = self.bytes.get().unwrap().split_first()?;
            Some(match tag {
                0 => Data::Text(String::from_utf8(payload.to_vec()).ok()?),
                1 => Data::Image(Image::read(Cursor::new(payload)).ok()?),
                2 => Data::Media(maverick_os::Media::read(Cursor::new(payload.to_vec())).ok()?),
                3 => Data::File(PathBuf::from(String::from_utf8(payload.to_vec()).ok()?)),
                _ => return None,
            })
        }).as_ref()
    }

    pub fn create(air: &Air, media: Media, recipients: &[Name]) -> Id {
        let instance = air.instances::<Media>().create((Id::random(), media));
        let me = air.me();
        for recipient in recipients {
            if *recipient != me {instance.share(*recipient);}
        }
        instance.id()
    }

    pub fn share(air: &Air, id: Id, recipients: &[Name]) {
        let instances = air.instances::<Media>().list();
        let Some(instance) = instances.get(&id) else {return;};
        let me = air.me();
        for recipient in recipients {
            if *recipient != me {instance.share(*recipient);}
        }
    }

    pub fn get(air: &Air, id: Id) -> Option<Data> {
        air.instances::<Media>().list().get(&id).and_then(|instance| instance.pending().data().cloned())
    }

    pub fn preview(air: &Air, id: Id) -> Option<String> {
        let instances = air.instances::<Media>().list();
        let media = instances.get(&id)?.pending();
        Some(match media.bytes()[0] {
            0 => std::str::from_utf8(&media.bytes()[1..]).unwrap().into(),
            1 => "Photo".into(),
            2 => "Video".into(),
            3 => "File".into(),
            _ => unreachable!(),
        })
    }

    pub fn image(&self) -> Option<Image> {
        match self.data()? {
            Data::Image(image) => Some(image.clone()),
            _ => None,
        }
    }

    fn from_bytes(bytes: Vec<u8>) -> Option<Media> {
        let (&tag, payload) = bytes.split_first()?;
        match tag {
            0 | 3 => {std::str::from_utf8(payload).ok()?;}
            1 | 2 => {}
            _ => return None,
        }
        Some(Media {data: Arc::new(OnceLock::new()), bytes: Arc::new(OnceLock::from(bytes))})
    }
}
