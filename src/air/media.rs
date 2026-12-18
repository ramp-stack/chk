use air::{Contract, Id, Metadata, Name, live::Air};
use maverick_os::{Data, Format, Image, ImageFormat};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use std::{hash::{Hash, Hasher}, io::Cursor, path::PathBuf};

#[derive(Debug, Clone)]
pub struct Media(pub Data);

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
        serializer.serialize_bytes(&self.to_bytes())
    }
}

impl<'de> Deserialize<'de> for Media {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Media, D::Error> {
        let bytes = Vec::<u8>::deserialize(deserializer)?;
        Media::from_bytes(&bytes).ok_or_else(|| serde::de::Error::custom("invalid media bytes"))
    }
}

impl PartialEq for Media {
    fn eq(&self, other: &Media) -> bool {self.to_bytes() == other.to_bytes()}
}

impl Eq for Media {}

impl Hash for Media {
    fn hash<H: Hasher>(&self, state: &mut H) {self.to_bytes().hash(state);}
}

impl Media {
    pub fn create(air: &Air, data: Data, recipients: &[Name]) -> Id {
        let instance = air.instances::<Media>().create((Id::random(), Media(data)));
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
        air.instances::<Media>().list().get(&id).map(|instance| instance.pending().0.clone())
    }

    pub fn image(&self) -> Option<Image> {
        match &self.0 {
            Data::Image(image) => Some(image.clone()),
            _ => None,
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        match &self.0 {
            Data::Text(text) => {
                let mut bytes = vec![0];
                bytes.extend(text.as_bytes());
                bytes
            }
            Data::Image(image) => {
                let mut bytes = vec![1];
                image.write(&mut bytes, ImageFormat::Png).unwrap();
                bytes
            }
            Data::Media(media) => {
                let mut bytes = vec![2];
                for chunk in media.encode(Format::Mkv_Ffv1_PcmF32le).unwrap() {
                    bytes.extend(chunk.unwrap());
                }
                bytes
            }
            Data::File(path) => {
                let mut bytes = vec![3];
                bytes.extend(path.to_string_lossy().as_bytes());
                bytes
            }
        }
    }

    fn from_bytes(bytes: &[u8]) -> Option<Media> {
        let (&tag, payload) = bytes.split_first()?;
        let data = match tag {
            0 => Data::Text(String::from_utf8(payload.to_vec()).ok()?),
            1 => Data::Image(Image::read(Cursor::new(payload)).ok()?),
            2 => Data::Media(maverick_os::Media::read(Cursor::new(payload.to_vec())).ok()?),
            3 => Data::File(PathBuf::from(String::from_utf8(payload.to_vec()).ok()?)),
            _ => return None,
        };
        Some(Media(data))
    }
}
