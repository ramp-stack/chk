use air::Secret;
use air_server::Client;
use futures::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use prism::Context;
use prism::air::{Air, Contract, Id, Instance, Instances, Metadata, Name};
use prism::drawable::Drawable;
use prism::service::Service;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use std::collections::HashSet;
use std::sync::Arc;

use crate::closure::{FormSubmit, ValidityFn};
use crate::design_system::{AvatarContent, AvatarIconStyle, Icons, Value, ProfileView};
use crate::form::{FormItem, FormValues, State};
use crate::items::{Action, Input};
use crate::{Display, FormComplete, FormValidState, PageType};
use super::Username;

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum PublicProfileAction {
    ChangeUsername(String),
    ChangeAbout(String),
    ChangeAvatar(AvatarContent),
    Initialize(String),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PublicProfile {
    pub name: Name,
    pub username: String,
    pub about: String,
    pub avatar: AvatarContent,
    initialized: bool,
}

impl Contract for PublicProfile {
    type Message = PublicProfileAction;
    type Init = ();
    type Result = Result<(), String>;

    fn id() -> Id {Id::hash("PublicProfile.Shared.v1")}

    fn init(_: (), metadata: Metadata) -> Self {
        PublicProfile {
            name: metadata.signer, username: String::new(), about: String::new(),
            avatar: AvatarContent::default(), initialized: false,
        }
    }

    fn apply(&mut self, message: PublicProfileAction, metadata: Metadata) -> Result<(), String> {
        if metadata.signer != self.name {
            return Err("Only the profile owner can edit this profile.".into());
        }
        match message {
            PublicProfileAction::ChangeUsername(username) => {
                let username = username.trim();
                if username.is_empty() {return Err("Username cannot be empty".into());}
                self.username = username.into();
                self.initialized = true;
            }
            PublicProfileAction::ChangeAbout(about) => self.about = about,
            PublicProfileAction::ChangeAvatar(avatar) => self.avatar = avatar,
            PublicProfileAction::Initialize(username) => {
                if self.initialized {return Ok(());}
                let username = username.trim();
                if username.is_empty() {return Err("Username cannot be empty".into());}
                self.username = username.into();
                self.initialized = true;
            }
        }
        Ok(())
    }
}

impl PublicProfile {
    pub fn me(ctx: &mut Context) -> Instance<PublicProfile> {
        let profile = PublicProfile::own(&ctx.air);
        PublicProfileRequest::request(&ctx.air, None);
        profile
    }

    pub fn from_name(ctx: &mut Context, name: Name) -> Option<Instance<PublicProfile>> {
        if let Some(profile) = PublicProfile::find(&ctx.air, name) {return Some(profile);}
        PublicProfileRequest::request(&ctx.air, Some(name));
        None
    }

    pub fn to_view(&self) -> ProfileView {
        ProfileView {name: self.name, username: self.username.clone(), pfp: self.avatar.clone()}
    }

    pub fn editing(
        mut profile: Instance<PublicProfile>, mut display: Vec<Display>,
        username_validation: Option<Box<dyn ValidityFn>>, avatar: Option<(Uuid, Action)>,
        header: Option<(Icons, Action)>, header_badge: Value<bool>,
    ) -> PageType {
        let initial = profile.pending().clone();
        let mut saved = initial.clone();
        let (avatar_id, avatar_action) = avatar.unwrap_or_else(|| {
            let id = Uuid::new_v4();
            (id, Action::pick_photo(id))
        });
        let username_validation = username_validation.unwrap_or_else(|| Box::new(
            |_: &mut Context, username: String| {
                if username.trim().is_empty() {
                    FormValidState::Invalid
                } else {FormValidState::Valid}
            },
        ));
        let avatar = FormItem::new("Avatar", Input::avatar_with_id(
            avatar_id, initial.avatar, Some((Icons::Edit, AvatarIconStyle::Secondary)),
            Some(avatar_action),
        ), Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true));
        let username = FormItem::text_with_preset(
            "Username", &initial.username, None, None, username_validation,
        );
        let about = FormItem::text_with_preset(
            "About me", &initial.about, None, None,
            |_: &mut Context, _: String| FormValidState::Valid,
        );
        let items = vec![avatar, username, about];
        let save = Box::new(move |ctx: &mut Context, values: &FormValues| {
            if profile.pending().name != ctx.air.me() {
                return FormComplete::Error("Only the profile owner can edit this profile.".into());
            }
            if let Some(State::Text(value)) = values.get(1) && value.trim().is_empty() {
                return FormComplete::Stay;
            }
            let mut updates = Vec::new();
            let mut draft = saved.clone();
            if let Some(State::Text(username)) = values.get(1) && username.trim() != saved.username {
                updates.push(profile.send(PublicProfileAction::ChangeUsername(username.into())));
                draft.username = username.trim().into();
            }
            if let Some(State::Text(about)) = values.get(2) && *about != saved.about {
                updates.push(profile.send(PublicProfileAction::ChangeAbout(about.into())));
                draft.about = about.into();
            }
            if let Some(State::Avatar(avatar)) = values.get(0) && *avatar != saved.avatar {
                updates.push(profile.send(PublicProfileAction::ChangeAvatar(avatar.clone())));
                draft.avatar = avatar.clone();
            }
            if updates.is_empty() {return FormComplete::Continue;}
            for update in &updates {
                if let Err(error) = &*update.pending() {return FormComplete::Error(error.clone());}
            }
            saved = draft;
            FormComplete::pending(async move {
                for update in updates {
                    if let Err(error) = update.confirmed().await {return FormComplete::Error(error);}
                }
                FormComplete::Continue
            })
        }) as Box<dyn FormSubmit>;
        display.push(Display::instructions(
            "This is a public profile. All information can be viewed by anyone.",
        ));
        PageType::Edit {
            title: "My profile".into(), header, header_badge,
            items,
            display, on_save: save,
        }
    }

    pub fn find(air: &Air, name: Name) -> Option<Instance<PublicProfile>> {
        air.instances::<PublicProfile>().list().into_values().find(|profile| {
            let profile = profile.pending();
            profile.name == name && profile.initialized
        })
    }

    pub fn own(air: &Air) -> Instance<PublicProfile> {
        let mut profile = PublicProfile::find(air, air.me())
            .unwrap_or_else(|| air.instances::<PublicProfile>().create(()));
        if !profile.pending().initialized {
            profile.send(PublicProfileAction::Initialize(Username::generate()));
        }
        profile
    }
}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
struct PublicProfileRequest {
    owner: Option<Name>,
    requester: Name,
}

impl PublicProfileRequest {
    pub fn request(air: &Air, owner: Option<Name>) {
        let requests = air.instances::<PublicProfileRequest>();
        let requested = requests.list().into_values().any(|request| {
            let request = request.pending();
            request.requester == air.me() && request.owner == owner
        });
        if !requested {requests.create(owner);}
        air.start::<PublicProfiles>(());
    }
}

impl Contract for PublicProfileRequest {
    type Message = ();
    type Init = Option<Name>;
    type Result = ();

    fn id() -> Id {Id::hash("PublicProfile.Discovery.v1")}
    fn init(owner: Option<Name>, metadata: Metadata) -> Self {
        PublicProfileRequest {owner, requester: metadata.signer}
    }
    fn apply(&mut self, _: (), _: Metadata) {}
}

struct PublicProfiles {
    requests: Instances<PublicProfileRequest>,
    air: Air,
    client: Arc<Client>,
    pending: FuturesUnordered<BoxFuture<'static, ()>>,
    requested: HashSet<Option<Name>>,
}

impl Service for PublicProfiles {
    type Init = ();
    type Predicate = Option<Instance<PublicProfileRequest>>;

    async fn init(air: Air, _: ()) -> PublicProfiles {
        let requests = air.instances::<PublicProfileRequest>();
        let client = crate::ContractDelivery::connect().await;
        let mut service = PublicProfiles {
            requests, air, client, pending: FuturesUnordered::new(), requested: HashSet::new(),
        };
        for request in service.requests.list().into_values() {service.request(&request);}
        service
    }

    async fn predicate(&mut self) -> Option<Instance<PublicProfileRequest>> {
        tokio::select! {
            request = self.requests.next() => Some(request),
            _ = self.pending.next(), if !self.pending.is_empty() => None,
        }
    }
    async fn handle(&mut self, request: Option<Instance<PublicProfileRequest>>) {
        if let Some(request) = request {self.request(&request);}
    }
}

impl PublicProfiles {
    pub fn mailbox() -> Secret {
        // This identity is deliberately public. It discovers only explicitly shared public profiles.
        serde_json::from_str(concat!(
            "{\"name\":\"021c6dec9cb7762fb0ae6b8fcc920e7fc94c6737e9091030c2eef42d47153ff4b8\",",
            "\"temporary\":\"1ed3f3ea0d91d4e60e485dd4d37b7448bc93b83b870d019ecc226a65995120f5\",",
            "\"path\":[]}",
        )).unwrap()
    }

    pub fn request(&mut self, request: &Instance<PublicProfileRequest>) {
        let request = request.pending();
        if request.requester != self.air.me() || !self.requested.insert(request.owner) {return;}
        match request.owner {
            None => self.pending.push(Box::pin(PublicProfiles::publish(self.air.clone()))),
            Some(owner) if PublicProfile::find(&self.air, owner).is_none() => {
                self.pending.push(Box::pin(PublicProfiles::lookup(
                    self.air.clone(), self.client.clone(), owner,
                )));
            }
            Some(_) => {},
        }
    }

    pub async fn publish(air: Air) {
        let mut profile = PublicProfile::own(&air);
        loop {
            if profile.confirmed().is_some_and(|profile| profile.initialized) {
                profile.share(PublicProfiles::mailbox().name());
                return;
            }
            profile.next().await;
        }
    }

    pub async fn lookup(air: Air, client: Arc<Client>, owner: Name) {
        let transfer = async {
            let mut profile = crate::ContractDelivery::receive_from::<PublicProfile>(
                air.clone(), client, owner, PublicProfiles::mailbox(),
                move |location| location.instance == Id::hash(&((), owner)),
            ).await;
            while !profile.pending().initialized {profile.next().await;}
        };
        tokio::select! {
            _ = PublicProfiles::observed(&air, owner) => {},
            _ = transfer => {},
        }
    }

    pub async fn observed(air: &Air, owner: Name) {
        let mut profiles = air.instances::<PublicProfile>();
        loop {
            if let Some(mut profile) = profiles.list().into_values()
                .find(|profile| profile.pending().name == owner)
            {
                loop {
                    if profile.pending().initialized {return;}
                    profile.next().await;
                }
            }
            profiles.next().await;
        }
    }
}

