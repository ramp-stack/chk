use air::{Id, Name};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{RgbaImage, ImageEncoder};
use maverick_os::{Image, ImageFormat, Pixel};
use serde_with::{SerializeAs, DeserializeAs};
use serde::{Deserialize, Serialize, Serializer, Deserializer};

use std::{hash::{Hash, Hasher}, sync::Arc};

type JpegData = (Arc<[u8]>, (u32, u32));

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

impl Attachment {
    pub fn to_image(image: &RgbaImage) -> Image {
        let pixels = image.pixels().map(|pixel| Pixel {
            red: pixel[0], green: pixel[1], blue: pixel[2], alpha: pixel[3],
        }).collect();
        Image::new(image.dimensions(), pixels)
    }

    pub fn from_image(image: &Image) -> Result<RgbaImage, String> {
        let (width, height) = image.dimensions;
        let raw: Vec<u8> = image.iter().flat_map(|pixel| [pixel.red, pixel.green, pixel.blue, pixel.alpha]).collect();
        RgbaImage::from_raw(width, height, raw).ok_or_else(|| "Invalid image dimensions".to_string())
    }
}

impl SerializeAs<RgbaImage> for Attachment {
    fn serialize_as<S: serde::Serializer>(image: &RgbaImage, serializer: S) -> Result<S::Ok, S::Error> {
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes).write_image(
            image.as_raw(), image.width(), image.height(), image::ColorType::Rgba8,
        ).map_err(serde::ser::Error::custom)?;
        Attachment {name: String::new(), media_type: "image/png".into(), bytes}.serialize(serializer)
    }
}
impl<'de> DeserializeAs<'de, RgbaImage> for Attachment {
    fn deserialize_as<D: serde::Deserializer<'de>>(deserializer: D) -> Result<RgbaImage, D::Error> {
        image::load_from_memory(&Attachment::deserialize(deserializer)?.bytes)
            .map(|image| image.into_rgba8()).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Photo {
    #[serde(serialize_with = "Photo::save_jpeg", deserialize_with = "Photo::read_jpeg")]
    pub jpeg: (Arc<[u8]>, (u32, u32)),
    pub width: u32,
    pub height: u32,
}

impl Photo {
    pub fn size(&self) -> (u32, u32) {self.jpeg.1}
    pub fn jpeg(&self) -> &[u8] { &self.jpeg.0 }
    pub fn to_image(&self) -> Result<Image, String> {Image::read(self.jpeg())}

    pub fn from_image(image: &Image) -> Result<Photo, String> {
        let (width, height) = image.dimensions;
        if width == 0 || height == 0 {return Err("Image dimensions cannot be zero".into());}
        let mut bytes = Vec::new();
        image.write(&mut bytes, ImageFormat::Jpeg)?;
        Ok(Photo {jpeg: (bytes.into(), (width, height)), width, height})
    }

    pub fn save_jpeg<S: Serializer>(jpeg: &JpegData, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&jpeg.0))
    }

    pub fn read_jpeg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<JpegData, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = STANDARD.decode(text).map_err(serde::de::Error::custom)?;
        let image = image::load_from_memory(&bytes).map_err(serde::de::Error::custom)?;
        Ok((bytes.into(), (image.width(), image.height())))
    }
}

impl Hash for Photo {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.jpeg.0.hash(state);
        self.width.hash(state);
        self.height.hash(state);
    }
}

impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Photo({}x{}, {} bytes)", self.width, self.height, self.jpeg.0.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Video {
    pub clip: Id,
    pub poster: Photo,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sticker {
    pub bytes: Arc<[u8]>,
    pub image: Arc<RgbaImage>,
}

impl Hash for Sticker {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.bytes.hash(state);
        self.image.dimensions().hash(state);
        self.image.as_raw().hash(state);
    }
}

impl Serialize for Sticker {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&self.bytes))
    }
}

impl<'de> Deserialize<'de> for Sticker {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        let bytes = STANDARD.decode(encoded).map_err(serde::de::Error::custom)?;
        let image = image::load_from_memory(&bytes).map_err(serde::de::Error::custom)?.into_rgba8();
        Ok(Sticker {bytes: bytes.into(), image: Arc::new(image)})
    }
}

impl Sticker {
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        let image = image::load_from_memory(bytes.as_slice()).map(|image| image.into_rgba8()).ok()?;
        Some(Sticker {bytes: bytes.into(), image: Arc::new(image)})
    }

    pub fn bytes(&self) -> &[u8] { &self.bytes }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Gif {
    pub id: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub preview: String,
}

impl Gif {
    pub fn pasted_url(text: &str) -> Option<String> {
        let text = text.trim();
        if text.chars().any(char::is_whitespace) {return None;}
        let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"))?;
        let (host, path) = rest.split_once('/')?;
        let path = path.split(['?', '#']).next()?;
        if path.to_ascii_lowercase().ends_with(".gif") {return Some(text.into());}
        if matches!(host.to_ascii_lowercase().as_str(), "giphy.com" | "www.giphy.com" | "i.giphy.com" | "media.giphy.com") {
            let id = if path.starts_with("media/") {path.split('/').nth(1)?}
                else {path.trim_end_matches('/').rsplit('/').next()?.rsplit('-').next()?};
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Some(format!("https://media.giphy.com/media/{id}/giphy.gif"));
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MessageContent {
    Text(String), Sticker(Sticker), Gif(Gif), Photo(Photo), Video(Video),
    System(SystemMessage),
}
impl MessageContent {
    pub fn summary(&self) -> &str {
        match self {
            MessageContent::Text(text) => text,
            MessageContent::Sticker(_) => "Sticker", MessageContent::Gif(_) => "GIF",
            MessageContent::Photo(_) => "Photo", MessageContent::Video(_) => "Video",
            MessageContent::System(_) => "",
        }
    }
    pub fn notice(&self) -> Option<&SystemMessage> {
        if let MessageContent::System(notice) = self {Some(notice)} else {None}
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Eq, Hash)]
pub enum SystemMessage {MemberAdded(Name), MemberLeft(Name), Announcement {author: Name, text: String}}
impl SystemMessage {
    pub fn member(&self) -> Name {
        match self {
            SystemMessage::MemberAdded(name) | SystemMessage::MemberLeft(name) => *name,
            SystemMessage::Announcement {author, ..} => *author,
        }
    }
    pub fn text(&self, username: &str) -> String {
        match self {
            SystemMessage::MemberAdded(_) => format!("{username} was added"),
            SystemMessage::MemberLeft(_) => format!("{username} left"),
            SystemMessage::Announcement {text, ..} => text.clone(),
        }
    }
    pub fn text_for(&self, viewer: Name, username: &str) -> String {
        if self.member() != viewer {return self.text(username);}
        match self {
            SystemMessage::MemberAdded(_) => "You were added".into(),
            SystemMessage::MemberLeft(_) => "You left".into(),
            SystemMessage::Announcement {text, ..} => text.clone(),
        }
    }
}

