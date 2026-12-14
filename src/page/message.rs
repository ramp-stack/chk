use prism::{Context, air::Instance};
use prism::events::ChangeHandler;
use prism::hardware::Data;
use ptsd::layout::Offset;
use ptsd::navigation::NavigationEvent;
use ptsd::utils::Timestamp;

use std::{cell::Cell, rc::Rc, sync::Arc};

use crate::design_system::{HeaderIcon, Icons, MessageView, Theme};
use crate::moderation::media::{MediaState, ReceivedMedia};
use crate::profile::Profile;
use crate::messages::{Message, MessageContent, ChatRoom, ChatRoomAction, RoomView, VideoClip};
use crate::{Action, ActionItem, Bumper, ContactInvitations, ContractWatch, Display, Flow,
    ListWatch, Page, ProfileFeature, Watch};

impl Message {
    pub fn details(
        &self, invitations: &ContactInvitations, ctx: &mut Context, room: Instance<ChatRoom>,
        pops: usize, features: Vec<ProfileFeature>,
    ) -> Page {
        let data = RoomView::new(ctx, &room);
        let allowed = data.visible(ctx.air.me())
            && data.acceptance(ctx.air.me()) == Some(true);
        let missing = matches!(&data, crate::messages::RoomView::Left(_)) && !data.messages(ctx.air.me()).any(|stored| stored.id == self.id);
        drop(data);
        if !allowed || missing {
            return Page::messaging(
                ctx, invitations, room, (!allowed).then_some(self.id), features,
            );
        }
        self.page(invitations, ctx, room, pops, features)
    }

    pub fn report_action(&self, ctx: &Context) -> Option<ActionItem> {
        if self.author == ctx.air.me() || matches!(self.body, MessageContent::System(_)) {return None;}
        let moderation = crate::Moderation::get(ctx)?;
        Some(moderation.action(self.author, crate::moderation::contracts::ReportKind::User, "Report"))
    }

    pub fn open(
        &self, invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme,
        room: Instance<ChatRoom>, features: Vec<ProfileFeature>,
    ) {
        // A saved callback may outlive a decision changed on another device.
        if room.pending().acceptance(ctx.air.me()) != Some(true) {
            Flow::from(Page::messaging(
                ctx, invitations, room, None, features,
            )).show(ctx, theme);
            return;
        }
        // A left group's copy stays available after later live deletions.
        let current = RoomView::new(ctx, &room);
        if !current.visible(ctx.air.me())
            || ((matches!(&current, RoomView::Left(_)) || self.author != ctx.air.me())
                && !current.messages(ctx.air.me()).any(|message| message.id == self.id)) {
            return;
        }
        drop(current);
        let header = Some(HeaderIcon {
            icon: Icons::Info, badge: false.into(),
            action: {
                let (message, invitations, room, features) =
                    (self.clone(), invitations.clone(), room.clone(), features.clone());
                Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                    Flow::from(message.details(
                        &invitations, ctx, room.clone(), 2, features.clone(),
                    ))
                })
            },
        });
        Flow::from(match &self.body {
            MessageContent::Photo(photo) => Page::photo(photo.clone(), header),
            MessageContent::Video(video) => Page::video(video.clone(), header),
            _ => self.details(invitations, ctx, room, 1, features),
        }).show(ctx, theme);
    }

    pub fn to_view(
        &self, ctx: &mut Context, status: Option<String>, show_info: bool,
        on_click: impl FnMut(&mut Context, &Theme) + Clone + 'static,
    ) -> MessageView {
        MessageView {
            id: self.id,
            body: self.body.clone(), timestamp: Timestamp::from_u64(self.timestamp),
            author: Profile::from_name(ctx, match &self.body {
                MessageContent::System(notice) => notice.member(),
                _ => self.author,
            }).pending().visible(ctx).to_view(),
            status, show_info,
            media: (MediaState::Visible, None).into(),
            on_click: Box::new(on_click),
        }
    }

    pub fn page(
        &self, invitations: &ContactInvitations, ctx: &mut Context,
        room: Instance<ChatRoom>, pops: usize, features: Vec<ProfileFeature>,
    ) -> Page {
        let message = self.clone();
        let invitations = invitations.clone();
        let title = if self.author == ctx.air.me() {"Sent message"} else {"Received message"};
        let gif: Watch<Option<Arc<[u8]>>> = match &self.body {
            MessageContent::Gif(gif) => Watch::new(
                (ptsd::media::Gifs::get(ctx), gif.clone()),
                async |(gifs, gif)| {
                    if ChangeHandler::ready(gifs.bytes(gif)).is_some() {std::future::pending::<()>().await;}
                    gifs.bytes(gif).await.unwrap();
                },
                |(gifs, gif)| ChangeHandler::ready(gifs.bytes(gif)).map(Result::unwrap),
            ),
            _ => None.into(),
        };
        Page::watching((
            ContractWatch::new(room), ContractWatch::new(Profile::from_name(ctx, self.author)),
            (ReceivedMedia::get(ctx), gif,
                matches!(self.body, MessageContent::Video(_)).then(ListWatch::<VideoClip>::default)),
        ), move |ctx, _, (room, _, (_, gif, _))| {
            let data = RoomView::new(ctx, &room);
            let left = matches!(&data, RoomView::Left(_));
            Page::display(title, if let Some(current_message) = message.current(ctx, &room)
                && data.visible(ctx.air.me()) {
                let confirmed = if left {
                    current_message.author != ctx.air.me() || data.confirmed_sent(&room, ctx.air.me()).contains(&current_message.id)
                } else {
                    room.confirmed().is_some_and(|room| room.messages(ctx.air.me())
                        .any(|stored| stored.id == current_message.id))
                };
                let is_mine = message.author == ctx.air.me();
                let author = message.author;

                let mut actions = Vec::new();
                if !left && confirmed && !matches!(message.body, MessageContent::System(_)) {
                    let current_message = message.clone();
                    let mut delete_room = room.clone();
                    let owner = ctx.air.me();
                    let deleted = Rc::new(Cell::new(false));
                    let delete = Action::custom(move |ctx: &mut Context, _: &Theme| {
                        if ctx.air.me() != owner || deleted.get() {return;}
                        if !delete_room.pending().members.contains(&owner) {return;}
                        let Some(current_message) = current_message.current(ctx, &delete_room) else {return;};
                        if !delete_room.confirmed().is_some_and(|room| room.messages(ctx.air.me())
                            .any(|stored| stored.id == current_message.id)) {return;}
                        deleted.set(true);
                        delete_room.send(ChatRoomAction::DeleteMessage(current_message.id));
                        // Close this confirmation before leaving the original message pages.
                        ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                            (0..pops).for_each(|_| ctx.emit(NavigationEvent::Pop));
                        }));
                    });
                    actions.push(ActionItem::new(Action::flow(Flow::action_target(
                        ("Delete message", "Are you sure you want to delete this message?"),
                        Display::icon(Icons::Delete), ("Delete", delete),
                        ("Cancel", Action::None), None,
                    )), "Delete", Icons::Delete));
                }
                if ReceivedMedia::state(
                    ctx, current_message.author, current_message.id, &current_message.body,
                ) == MediaState::Visible {
                    if let Some(copy) = ActionItem::copy_message(ctx, &message.body) {actions.push(copy);}
                    let video = match &current_message.body {
                        MessageContent::Video(video) => VideoClip::find(ctx, video.clip), _ => None,
                    };
                    if match &current_message.body {
                        MessageContent::Photo(_) | MessageContent::Sticker(_) => true,
                        MessageContent::Video(_) => video.is_some(),
                        MessageContent::Gif(_) => gif.is_some(),
                        MessageContent::Text(_) | MessageContent::System(_) => false,
                    } {
                        let message = current_message.clone();
                        let room = room.clone();
                        actions.push(ActionItem::new(Action::custom(move |ctx: &mut Context, _: &Theme| {
                            let data = RoomView::new(ctx, &room);
                            if !data.visible(ctx.air.me())
                                || ((matches!(&data, RoomView::Left(_)) || message.author != ctx.air.me())
                                    && !data.messages(ctx.air.me()).any(|stored| stored.id == message.id))
                                || ReceivedMedia::state(ctx, message.author, message.id, &message.body)
                                    != MediaState::Visible {return;}
                            ctx.hardware.share(&match &message.body {
                                MessageContent::Photo(photo) => Data::encoded_media(photo.jpeg()).unwrap(),
                                MessageContent::Sticker(sticker) => Data::Image(sticker.image()),
                                MessageContent::Video(_) => Data::encoded_media(video.as_deref().unwrap()).unwrap(),
                                MessageContent::Gif(_) => Data::encoded_media(gif.as_deref().unwrap()).unwrap(),
                                MessageContent::Text(_) | MessageContent::System(_) => return,
                            });
                        }), "Share", Icons::Send));
                    }
                }
                let invitations = invitations.clone();
                let features = features.clone();
                actions.push(ActionItem::new(Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                    let mut profile = Profile::from_name(ctx, author);
                    Flow::from(Page::profile(&invitations, ctx, &mut profile, features.clone()))
                }), "View profile", Icons::Profile));
                if !is_mine && confirmed && !matches!(current_message.body, MessageContent::System(_))
                    && let Some(report) = current_message.report_action(ctx) {
                    actions.push(report);
                }

                let mut info = vec![("Sender".into(), if is_mine {"You".into()}
                    else {Profile::from_name(ctx, author).pending().visible(ctx).username})];
                if is_mine {
                    info.push(("Status".into(), if confirmed {"Sent"} else {"Sending…"}.into()));
                }
                let timestamp = Timestamp::from_u64(current_message.timestamp);
                info.extend([
                    ("Time sent".into(), timestamp.time()),
                    ("Date sent".into(), timestamp.date()),
                ]);
                vec![
                    Display::messages(vec![current_message.to_view(
                        ctx, None, false, |_: &mut Context, _: &Theme| {},
                    )], false),
                    Display::table("Info", info, Some(actions)),
                ]
            } else {
                vec![Display::instructions("This message is no longer available.")]
            }, None, Bumper::None, Offset::Start)
        })
    }
}
