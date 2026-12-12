use prism::Context;
use prism::air::{Air, Metadata, Contract, Id, Name, Instance};
use prism::drawable::Drawable;
use ptsd::layout::Offset;
use rand::{seq::SliceRandom, Rng};
use uuid::Uuid;
use serde::{Deserialize, Serialize};

use crate::closure::FormSubmit;
use crate::design_system::{AvatarContent, AvatarIconStyle, Header, Icons, ProfileView, Theme};
use crate::form::{FormItem, FormValues, State};
use crate::items::{Action, Display, Input, Item, ListItem, Selector};
use crate::{Bumper, ContactInvitations, Flow, FormComplete, FormValidState, Value, Page, PageType};

mod public;
pub use public::{PublicProfile, PublicProfileAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFeature {Message, Mute, Block, Report}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ProfileAction {
    ChangeUsername(String), ChangeNotes(String), ChangeAvatar(AvatarContent),
    SetUsernameInit(String),
    // Append variants so existing signed actions retain their discriminants.
    #[serde(rename = "AcceptOrangeTerms", alias = "AcceptTermsOfService")]
    AcceptTermsOfService,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Profile {
    pub name: Option<Name>,
    pub username: String,
    pub notes: String,
    pub avatar: AvatarContent,
    init: bool,
    pub terms_of_service_accepted: bool,
}

// AIR caches nest this five-field tuple without framing. Keep its field count
// and replace the old final bool with flags: bit 0 is init, bit 1 is acceptance.
// Old postcard bool bytes (0/1) therefore upgrade with acceptance false, without
// reading into the next cached value. Accepted profiles (2/3) cannot be read by
// older builds whose final field is still a bool.
impl Serialize for Profile {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (
            &self.name, &self.username, &self.notes, &self.avatar,
            u8::from(self.init) | (u8::from(self.terms_of_service_accepted) << 1),
        ).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Profile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (name, username, notes, avatar, flags) =
            <(Option<Name>, String, String, AvatarContent, u8)>::deserialize(deserializer)?;
        if flags > 3 {
            return Err(serde::de::Error::custom("Invalid profile flags"));
        }
        Ok(Profile {
            name, username, notes, avatar, init: flags & 1 != 0,
            terms_of_service_accepted: flags & 2 != 0,
        })
    }
}

impl Contract for Profile {
    type Message = ProfileAction;
    type Init = Name;
    type Result = ();

    fn id() -> Id {Id::hash("Profile")}

    fn init(init: Name, _metadata: Metadata) -> Self {
        Profile {
            name: Some(init), username: "Orange Profile".to_string(), notes: String::new(),
            avatar: AvatarContent::default(), init: false, terms_of_service_accepted: false,
        }
    }

    fn apply(&mut self, message: ProfileAction, metadata: Metadata) {
        match message {
            ProfileAction::ChangeUsername(content) => self.username = content.to_string(),
            ProfileAction::ChangeNotes(content) => self.notes = content.to_string(),
            ProfileAction::ChangeAvatar(content) => self.avatar = content.clone(),
            ProfileAction::SetUsernameInit(content) => {
                if !self.init {
                    self.init = true;
                    self.username = content.to_string();
                }
            }
            ProfileAction::AcceptTermsOfService => {
                if self.name == Some(metadata.signer) {self.terms_of_service_accepted = true;}
            }
        }
    }
}

impl Profile {
    pub fn submit_selection(
        selector_id: Uuid, invitations: &ContactInvitations, theme: &Theme,
        excluded: Vec<Name>, input: &Input,
    ) -> Box<dyn FormSubmit> {
        let Input::Text {id: input_id, ..} = input else {panic!("Contact input must be text");};
        let input_id = *input_id;
        let invitations = invitations.clone();
        let theme = theme.clone();
        Box::new(move |ctx: &mut Context, values: &FormValues| {
            let Some(State::Text(value)) = values.get(0) else {return FormComplete::Stay;};
            let name = match invitations.validate_contact(ctx, value, &excluded, true) {
                Ok(name) => name,
                Err(_) => {
                    ctx.emit(crate::design_system::TextInputEvent::Changed {
                        id: input_id, value: value.to_string(),
                    });
                    return FormComplete::Action(Action::None);
                }
            };
            let profile = Profile::from_name(ctx, name);
            let Some(row) = ListItem::recipient(ctx, &theme, &profile.pending()) else {
                return FormComplete::Continue;
            };
            FormComplete::Reset(Selector::select(selector_id, row, name.to_string()))
        })
    }

    pub fn submit_contact(invitations: ContactInvitations, input: &Input, features: Vec<ProfileFeature>) -> Box<dyn FormSubmit> {
        let Input::Text {id, ..} = input else {panic!("Contact input must be text");};
        let id = *id;
        Box::new(move |ctx: &mut Context, values: &FormValues| {
            let Some(State::Text(value)) = values.get(0) else {return FormComplete::Stay;};
            let name = match invitations.validate_contact(ctx, value, &[], false) {
                Ok(name) => name,
                Err(_) => {
                    ctx.emit(crate::design_system::TextInputEvent::Changed {
                        id, value: value.to_owned(),
                    });
                    return FormComplete::Stay;
                }
            };
            let mut profile = Profile::from_name(ctx, name);
            FormComplete::Replace(Page::profile(&invitations, ctx, &mut profile, features.clone()))
        })
    }

    pub fn create(ctx: &mut Context, name: Name) -> Instance<Profile> {
        let mut profile = ctx.air.instances::<Profile>().create(name);
        profile.send(ProfileAction::SetUsernameInit(Username::generate()));
        profile
    }

    pub fn me(ctx: &mut Context) -> Instance<Profile> {
        let my_name = ctx.air.me();
        Profile::from_name(ctx, my_name)
    }

    pub fn from_name(ctx: &mut Context, name: Name) -> Instance<Profile> {
        if name != ctx.air.me() {PublicProfile::from_name(ctx, name);}
        Profile::for_air(&ctx.air, name)
    }

    pub fn for_air(air: &Air, name: Name) -> Instance<Profile> {
        air.instances::<Profile>().list().into_values()
            .find(|profile| profile.pending().name == Some(name)).unwrap_or_else(|| {
                let mut profile = air.instances::<Profile>().create(name);
                profile.send(ProfileAction::SetUsernameInit(Username::generate()));
                profile
            })
    }

    /// Resolve public presentation without overwriting private contact notes or edits.
    pub fn visible(&self, ctx: &mut Context) -> Profile {
        let mut profile = self.clone();
        if let Some(name) = self.name && let Some(public) = PublicProfile::from_name(ctx, name) {
            let public = public.pending();
            profile.username = public.username.clone();
            profile.avatar = public.avatar.clone();
            profile.notes = public.about.clone();
        }
        profile
    }

    pub fn try_from_name(ctx: &mut Context, name: Name) -> Option<Instance<Profile>> {
        ctx.air.instances::<Profile>().list().iter_mut().find_map(|profile| {
            if profile.1.pending().name == Some(name) {Some(profile.1.clone())} else {None}
        })
    }

    pub fn to_view(&self) -> ProfileView {
        ProfileView {
            name: self.name.unwrap(), username: self.username.clone(), pfp: self.avatar.clone(),
        }
    }

    pub fn name(&self) -> String {
        let c: Vec<_> = self.name.unwrap().to_string().chars().collect();
        format!(
            "{}...{}", c[..17].iter().collect::<String>(),
            c[c.len() - 4..].iter().collect::<String>()
        )
    }

    pub fn profile_view(
        invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, profile: Instance<Profile>,
        actions: Option<Vec<Display>>, contact: Option<Vec<Display>>, extra: Vec<Display>,
        features: Vec<ProfileFeature>,
    ) -> PageType {
        let name = profile.pending().name.unwrap();
        let title = profile.pending().visible(ctx).username;
        let is_me = name == ctx.air.me();
        let items = Display::profile(
            invitations, ctx, theme, profile.clone(), actions, contact, extra, features.clone(),
        ).into_iter().map(Item::Display).collect();
        let header = (is_me || PublicProfile::find(&ctx.air, name).is_none()).then(|| {
            let invitations = invitations.clone();
            (Icons::Edit, Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                let mut profile = profile.clone();
                let page = if PublicProfile::from_name(ctx, name).is_some() {
                    Page::profile(&invitations, ctx, &mut profile, features.clone())
                } else {
                    Page::from(Profile::editing(is_me, profile, ctx.window.is_mobile, None, None, false.into()))
                };
                Flow::new(vec![page])
            }))
        });
        PageType::Content {
            header: Header::stack(
                &title, header.map(|(icon, action)| (icon, action.get())),
            ),
            items, bumper: Bumper::None, offset: Offset::Start,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn editing(
        is_me: bool, profile: Instance<Profile>, is_mobile: bool, display: Option<Vec<Display>>,
        header: Option<(Icons, Action)>, header_badge: Value<bool>,
    ) -> PageType {
        let p = (*profile.pending()).clone();
        let mut saved = p.clone();
        let mut profile = profile;
        let avatar = FormItem::new("Avatar", Input::avatar_picker(
            p.avatar.clone(), Some((Icons::Edit, AvatarIconStyle::Secondary)),
        ), Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true));
        let username = FormItem::text_with_preset(
            "Username", &p.username, None, None,
            |_: &mut Context, value: String| {
                if value.trim().is_empty() {FormValidState::Invalid} else {FormValidState::Valid}
            },
        );
        let closure = Box::new(move |ctx: &mut Context, objects: &FormValues| {
            let name = profile.pending().name.unwrap();
            if name != ctx.air.me() && PublicProfile::from_name(ctx, name).is_some() {
                return FormComplete::Error(
                    "Only the profile owner can edit this public profile.".into(),
                );
            }
            if let Some(State::Text(result)) = objects.get(1) && *result != saved.username {
                profile.send(ProfileAction::ChangeUsername(result.to_string()));
                saved.username = result.to_string();
            }
            if let Some(State::Text(result)) = objects.get(2) && *result != saved.notes {
                profile.send(ProfileAction::ChangeNotes(result.to_string()));
                saved.notes = result.to_string();
            }
            if let Some(State::Avatar(result)) = objects.get(0) && *result != saved.avatar {
                profile.send(ProfileAction::ChangeAvatar(result.clone()));
                saved.avatar = result.clone();
            }
            FormComplete::Continue
        }) as Box<dyn FormSubmit>;

        let my_name = p.name.unwrap();
        let display = display.unwrap_or_else(|| if is_me {
            vec![Display::airname(my_name, Page::from(PageType::display_qr_code(
                "Share AirName", &my_name.to_string(), "Scan to share AirName.", is_mobile,
            )), vec![])]
        } else {
            vec![]
        });

        PageType::Edit {
            title: if is_me {"My profile"} else {"Edit profile"}.into(),
            header, header_badge,
            items: vec![avatar, username, FormItem::text_with_preset(
                "About me", &p.notes, None, None,
                |_: &mut Context, _: String| FormValidState::Valid,
            )],
            display, on_save: closure,
        }
    }
}

pub struct Username;
impl Username {
    pub fn generate() -> String {
        let parse = |s: &str| {
            s.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| l.to_string())
                .collect::<Vec<_>>()
        };
        let mut rng = rand::thread_rng();

        let prefix = parse(if rng.gen_bool(0.5) {
            include_str!("../../usernames/adjectives.txt")
        } else {
            include_str!("../../usernames/verbs.txt")
        });
        let noun = parse(if rng.gen_bool(0.5) {
            include_str!("../../usernames/animals.txt")
        } else {
            include_str!("../../usernames/foods.txt")
        });

        let f = |s: &str| {
            let mut o = String::with_capacity(s.len());
            let mut cap = true;
            for c in s.chars() {
                if c == ' ' || c == '-' {
                    cap = true;
                    continue;
                }
                if cap {
                    for u in c.to_uppercase() {o.push(u);}
                    cap = false;
                } else {o.push(c);}
            }
            o
        };

        format!("{}{}", f(prefix.choose(&mut rng).unwrap()), f(noun.choose(&mut rng).unwrap()))
    }
}
