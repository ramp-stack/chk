use std::rc::Rc;

use crate::*;

pub struct OrangeLinks;

impl OrangeLinks {
    fn url(name: Name) -> String {format!("https://orange.me/invite.html?name={name}")}

    fn parse(value: &str) -> Option<Name> {
        let trimmed = value.trim();
        if let Some(name) = [
            "https://orange.me/invite.html?name=",
            "https://www.orange.me/invite.html?name=",
            "orange-contact://contact/",
        ].iter().find_map(|prefix| trimmed.strip_prefix(prefix)) {
            if name.len() != 66 || !name.bytes().all(|byte| byte.is_ascii_hexdigit()) {return None;}
            let parsed: Name = name.parse().ok()?;
            return (parsed.to_string() == name).then_some(parsed);
        }
        trimmed.parse().ok()
    }

    fn validator() -> Rc<dyn Fn(&Value) -> Result<(), String>> {
        Rc::new(|value| {
            let Value::String(input) = value else {return Err(String::new());};
            OrangeLinks::parse(input).map(|_| ())
                .ok_or_else(|| "Enter a valid AirName or contact link.".into())
        })
    }

    fn resolve(ctx: &Context, values: &[Value]) -> Result<Name, String> {
        let Some(Value::String(input)) = values.first() else {
            return Err("Enter a valid AirName or contact link.".into());
        };
        let name = OrangeLinks::parse(input)
            .ok_or_else(|| "Enter a valid AirName or contact link.".to_string())?;
        profile::Profile::validate_contact(ctx, name)
    }
}

#[derive(Default)]
pub struct Orange;

impl Orange {
    fn messages_root(ctx: &Context) -> Activity {
        Activity::view(
            "Messages",
            Some(Action::open("New message", Orange::new_message(ctx))),
            None,
            Some(("search", Action::open("Search", Orange::search_messages(ctx)))),
            vec![Display::list(
                messages::ChatRoom::list_recent_messages(ctx, Orange::chat_room),
                Some("No messages yet.\nGet started by messaging a friend.".into()),
            )],
        )
    }

    fn contacts_root(ctx: &Context) -> Activity {
        Activity::view(
            "Contacts",
            Some(Action::open("New contact", Orange::new_contact(ctx))),
            None,
            Some(("search", Action::open("Search", Orange::search_contacts(ctx)))),
            vec![Display::list(
                messages::ChatRoom::list_contacts(ctx, Orange::contact_profile),
                Some("No contacts yet.\nGet started by adding a friend.".into()),
            )],
        )
    }

    fn profile_root(ctx: &Context) -> Activity {
        let profile = profile::Profile::me(ctx);
        let invite_url = OrangeLinks::url(profile.name);
        let airname = profile.name.to_string();
        Activity::view_and_edit(
            "My Profile",
            Some(("accounts", Action::open("Profiles", Orange::profiles_picker(ctx)))),
            vec![
                Item::Edit(Get::avatar("Avatar", false), profile.avatar_image()),
                Item::Edit(
                    Get::string("Username", true, Vec::new(), None),
                    profile.username.to_string(),
                ),
                Item::Edit(Get::string("About me", false, Vec::new(), None), airname),
                Item::Display(Display::data("AirName", airname, vec![
                    ("copy", Action::copy_text(airname)),
                    ("qr_code", Action::scan_qr()),
                    ("send", Action::share_text(invite_url)),
                    ("link", Action::run("Link to device", |ctx| Ok(Some(Orange::link_to_device(ctx))))),
                ])),
            ],
            move |ctx, values| profile::Profile::save(ctx, airname.clone(), values),
        )
    }

    fn chat_request(ctx: &Context, room: messages::ChatRoom) -> Activity {
        let instance = room.instance(ctx);
        Activity::view(
            room.title(ctx),
            Some(Action::send("Accept", instance.clone(), messages::ChatRoomAction::Respond(true))),
            Some(Action::send("Decline", instance, messages::ChatRoomAction::Respond(false))),
            None,
            vec![Display::avatar(room.avatar(ctx)), Display::text(room.request_text(ctx))],
        )
    }

    fn chat_room(ctx: &Context, room_id: Id) -> Activity {
        let room = messages::ChatRoom::get(ctx, room_id);
        if !room.is_accepted(ctx) {return Orange::chat_request(ctx, room);}
        room.mark_read(ctx);
        Activity::view_and_input(
            room.title(ctx),
            room.is_group().then(|| ("info", Action::open("Info", Orange::chat_info(ctx, room_id)))),
            vec![Display::messages(room_id, None, None, Some(Rc::new(move |ctx, msg| {
                Action::open("Message", Orange::message_details(
                    ctx, &messages::ChatRoom::get(ctx, room_id), msg,
                ))
            })))],
            "Message",
            vec![Action::PickImage, Action::TakePhoto, Action::PickVideo, Action::PickGif],
            move |ctx, value| room.send_message(ctx, value),
        )
    }

    fn message_details(
        ctx: &Context, room: &messages::ChatRoom, message: messages::Message,
    ) -> Activity {
        Activity::view("Message info", None, None, None, vec![
            Display::messages(room.id, Some(vec![message.id]), None, None),
            Display::table("Info", room.message_info(ctx, &message), vec![
                ("delete", Action::send("Delete", room.instance(ctx), messages::ChatRoomAction::DeleteMessage(message.id))),
                ("copy", Action::copy_text(message.text())),
                ("profile", Action::open("View profile", Orange::contact_profile(ctx, message.author))),
                ("report", Action::open("Report", Orange::report_user(&ctx.air(), message.author))),
            ]),
        ])
    }

    fn chat_info(ctx: &Context, room_id: Id) -> Activity {
        let room = messages::ChatRoom::get(ctx, room_id);
        let (mute_title, mute_icon, mute_body, mute_activity) = match room.is_muted(ctx) {
            true => ("Unmute group", "unmute", "Notifications muted", Orange::unmute(ctx, room_id)),
            false => ("Mute group", "mute", "Notifications enabled", Orange::mute(ctx, room_id)),
        };

        Activity::view_and_edit("Group info", None,
            vec![
                Item::Edit(Get::avatar("Group photo", false), room.avatar(ctx)),
                Item::Edit(
                    Get::string("Group name", true, Vec::new(), None),
                    room.title(ctx),
                ),
                Item::Display(Display::data(mute_title, mute_body, vec![
                    (mute_icon, Action::open(mute_title, mute_activity)),
                ])),
                Item::Display(Display::data_list(
                    "Group members",
                    format!("This group has {} members.", room.members.len()),
                    room.list_members(ctx, |ctx, id| Orange::contact_profile(ctx, id)),
                    vec![("add", Action::open("Add Members", Orange::add_members(ctx, room_id)))],
                )),
                Item::Display(Display::data(
                    "Leave group",
                    format!("Are you sure you want to leave {}?", room.title(ctx)),
                    vec![("leave", Action::open("Leave group", Orange::leave_group(ctx, room_id)))],
                )),
            ],
            move |ctx, values| messages::ChatRoom::save(ctx, room_id, values),
        )
    }

    fn mute(ctx: &Context, room_id: Id) -> Activity {
        let room = messages::ChatRoom::get(ctx, room_id);
        let done = Activity::view(
            format!("{} muted", room.title(ctx)), Some(Action::Done), None, None,
            vec![Display::avatar(room.avatar(ctx)), Display::text(format!("{name} has been muted"))],
        );
        Activity::view(
            format!("Mute {}", room.title(ctx)),
            Some(Action::run("Mute", move |ctx| {
                room.set_muted(ctx, true);
                Ok(Some(done.clone()))
            })),
            Some(Action::Cancel),
            None,
            vec![
                Display::avatar(room.avatar(ctx)),
                Display::text(format!("Are you sure you want to mute {name}?")),
            ],
        )
    }

    fn unmute(ctx: &Context, room_id: Id) -> Activity {
        let room = messages::ChatRoom::get(ctx, room_id);
        let done = Activity::view(
            format!("{} unmuted", room.title(ctx)), Some(Action::Done), None, None,
            vec![Display::avatar(room.avatar(ctx)), Display::text(format!("{name} has been unmuted"))],
        );

        Activity::view(
            format!("Unmute {}", room.title(ctx)),
            Some(Action::run("Unmute", move |ctx| {
                room.set_muted(ctx, false);
                Ok(Some(done.clone()))
            })),
            Some(Action::Cancel),
            None,
            vec![
                Display::avatar(avatar),
                Display::text(format!("Are you sure you want to unmute {name}?")),
            ],
        )
    }


    fn leave_group(ctx: &Context, room_id: Id) -> Activity {
        let room = messages::ChatRoom::get(ctx, room_id);
        let name = room.title(ctx);
        let avatar = room.avatar(ctx);
        let left = Activity::view(
            format!("{} left", room.title(ctx)), Some(Action::Done), None, None,
            vec![Display::avatar(room.avatar(ctx)), Display::text(format!("You left the group {name}"))],
        );
        Activity::view(
            "Leave group",
            Some(Action::run("Leave", move |ctx| {
                room.leave(ctx);
                Ok(Some(left.clone()))
            })),
            Some(Action::Cancel),
            None,
            vec![
                Display::avatar(avatar),
                Display::text(format!("Are you sure you want to leave {name}?")),
            ],
        )
    }

    fn new_message(ctx: &Context) -> Activity {
        Activity::collect(
            "New message",
            vec![Get::select(
                "Contacts", profile::Profile::selectable_contacts(ctx, &[]), 1..,
                vec![Action::open("New contact", Orange::new_contact())],
            )],
            None,
            move |ctx, values| {
                let recipients = profile::Profile::selected(ctx, values[0].select());
                let room = messages::ChatRoom::start(ctx, recipients)?;
                Ok(Some(Orange::chat_room(ctx, room.id)))
            },
        )
    }

    fn add_members(ctx: &Context, room_id: Id) -> Activity {
        let room = messages::ChatRoom::get(ctx, room_id);
        Activity::collect(
            "Add members",
            vec![Get::select(
                "Contacts", profile::Profile::selectable_contacts(ctx, &room.members), 1..,
                vec![Action::open("New contact", Orange::new_contact())],
            )],
            None,
            move |ctx, values| {
                room.add_members(ctx, profile::Profile::selected(ctx, values[0].select()))?;
                Ok(None)
            },
        )
    }

    fn search_messages(ctx: &Context) -> Activity {
        Activity::search(
            "Messages",
            "Search",
            messages::ChatRoom::search_items(ctx, Orange::chat_room),
            Some("No matching messages.".into()),
        )
    }

    fn search_contacts(ctx: &Context) -> Activity {
        Activity::search(
            "Contacts",
            "Search",
            profile::Profile::search_items(ctx, Orange::contact_profile),
            Some("No matching contacts.".into()),
        )
    }

    fn public_profile(ctx: &Context, target: Name) -> Activity {
        let profile = profile::Profile::get(ctx, target);
        Activity::view("View profile", None, None, None, vec![
            Display::avatar(profile.avatar_image()),
            Display::actions(vec![
                ("message", Action::run("Message", move |ctx| {
                    let room = messages::ChatRoom::start(ctx, vec![target])?;
                    Ok(Some(Orange::chat_room(ctx, room.id)))
                })),
                match profile.is_muted() {
                    true => ("unmute", Action::open("Unmute", Orange::unmute(ctx, room.id))),
                    false => ("mute", Action::open("Mute", Orange::mute(ctx, room.id))),
                },
                match profile.is_blocked() {
                    true => ("unblock", Action::open("Unblock", Orange::unblock(ctx, target))),
                    false => ("block", Action::open("Block", Orange::block(ctx, target))),
                }
            ]),
            Display::data("Username", profile.username, Vec::new()),
            Display::data("About me", profile.about, Vec::new()),
            Display::data("AirName", target.to_string(), vec![
                ("copy", Action::copy_text(target.to_string())),
                ("qr_code", Action::open("Display QR code", Orange::share_qr(target))),
            ]),
            Display::actions(vec![
                ("report", Action::open("Report user", Orange::report_user(target))),
            ])
        ])
    }

    fn private_profile(ctx: &Context, target: Name) -> Activity {
        let profile = profile::Profile::get(ctx, target);
        Activity::view_and_edit("View contact", None, vec![
            Item::Edit(Get::avatar("Avatar", false), profile.avatar_image()),
            Item::Display(Display::actions(vec![
                ("message", Action::run("Message", move |ctx| {
                    let room = messages::ChatRoom::start(ctx, vec![target])?;
                    Ok(Some(Orange::chat_room(ctx, room.id)))
                })),
                match profile.is_muted() {
                    true => ("unmute", Action::open("Unmute", Orange::unmute(ctx, room.id))),
                    false => ("mute", Action::open("Mute", Orange::mute(ctx, room.id))),
                },
                match profile.is_blocked() {
                    true => ("unblock", Action::open("Unblock", Orange::unblock(ctx, target))),
                    false => ("block", Action::open("Block", Orange::block(ctx, target))),
                }
            ])),
            Item::Edit(Get::string("Username", true, Vec::new(), None), profile.username),
            Item::Edit(Get::string("About me", false, Vec::new(), None), profile.about),
            Item::Display(Display::data("AirName", target.to_string(), vec![
                ("copy", Action::copy_text(target.to_string())),
                ("qr_code", Action::open("Display QR code", Orange::share_qr(target))),
            ])),
            Item::Display(Display::actions(vec![
                ("report", Action::open("Report user", Orange::report_user(target))),
            ])),
        ], move |ctx, values| profile::Profile::save(ctx, target, values))
    }

    fn block(ctx: &Context, target: Name) -> Activity {
        let profile = profile::Profile::get(ctx, target);
        let avatar = profile.avatar_image();
        let name = profile.username;
        let done = Activity::view(
            format!("{name} blocked"), None, None, None,
            vec![Display::avatar(avatar.clone()), Display::text(format!("{name} has been blocked."))],
        );
        Activity::view(
            format!("Block {name}"),
            Some(Action::run("Block", move |ctx| {
                profile::Block::set(ctx, target, true);
                Ok(Some(done.clone()))
            })),
            Some(Action::Cancel),
            None,
            vec![
                Display::avatar(avatar),
                Display::text(format!("Are you sure you want to block {name}?")),
            ],
        )
    }

    fn unblock(ctx: &Context, target: Name) -> Activity {
        let profile = profile::Profile::get(ctx, target);
        let avatar = profile.avatar_image();
        let name = profile.username;
        let done = Activity::view(
            format!("{name} unblocked"), None, None, None,
            vec![Display::avatar(avatar.clone()), Display::text(format!("{name} has been unblocked."))],
        );
        Activity::view(
            format!("Unblock {name}"),
            Some(Action::run("Unblock", move |ctx| {
                profile::Block::set(ctx, target, false);
                Ok(Some(done.clone()))
            })),
            Some(Action::Cancel),
            None,
            vec![
                Display::avatar(avatar),
                Display::text(format!("Are you sure you want to unblock {name}?")),
            ],
        )
    }

    fn new_contact() -> Activity {
        Activity::collect(
            "New contact",
            vec![Get::string(
                "AirName", true, vec![Action::Paste, Action::scan_qr()],
                Some(OrangeLinks::validator()),
            )],
            None,
            move |ctx, values| {
                let target = OrangeLinks::resolve(ctx, values)?;
                Ok(Some(Orange::contact_profile(ctx, target)))
            },
        )
    }

    fn link_to_device(ctx: &Context) -> Activity {
        Activity::view("Link to device", None, None, None, vec![
            Display::qr_code(link::DeviceLink::offer(ctx, Orange::name())),
        ])
    }

    fn share_qr(target: Name) -> Activity {
        Activity::view(
            "Share AirName",
            Some(Action::share_text(OrangeLinks::url(target))),
            Some(Action::copy_text(target.to_string())),
            None,
            vec![
                Display::qr_code(target.to_string()),
                Display::text("Scan to share this AirName."),
            ],
        )
    }

    fn profiles_picker(ctx: &Context) -> Activity {
        Activity::view(
            "Profiles",
            Some(Action::open("Create", Orange::create_profile())),
            Some(Action::open("Link", Orange::scan_device_link())),
            None,
            vec![Display::list(ctx.accounts.profile_items(ctx), None)],
        )
    }

    fn create_profile() -> Activity {
        Activity::collect(
            "New profile",
            vec![Get::choice("New Profile", vec![
                ("Private", "Your profile details stay private. Others can personalize how you appear to them."),
                ("Public", "Anyone can view your profile information. Updates are visible to other people."),
            ])],
            None,
            |ctx, values| {
                ctx.accounts.create(ctx, [
                    profile::ProfileVisibility::Private, profile::ProfileVisibility::Public,
                ][values[0].choice()]);
                Ok(None)
            },
        )
    }

    fn scan_device_link() -> Activity {
        Activity::scan_qr(
            "Link to device",
            "Scan the Link to device code shown in My Profile on your other device.",
            |ctx, code| {
                link::DeviceLink::receive(ctx, code, Orange::name())?;
                Ok(None)
            },
        )
    }

    fn report_user(_subject: Name) -> Activity {
        Activity::collect(
            "Report",
            vec![
                Get::choice("Why are you reporting this?", vec![
                    ("Spam or scam", ""),
                    ("Harassment or bullying", ""),
                    ("Sexually explicit content", ""),
                    ("Violence or threats", ""),
                    ("Other", ""),
                ]),
                Get::string("Details (optional)", false, Vec::new(), None),
            ],
            Some(
                "Your AirName, the reported AirName, and your report details will be sent \
                 to the Orange moderation team.".into(),
            ),
            |_, _| Ok(Some(Activity::view(
                "Report queued",
                None,
                None,
                None,
                vec![
                    Display::text("Your submission is queued for the Orange moderation team."),
                    Display::text(
                        "Delivery requires a connection. \
                         This page will update when your submission is received.",
                    ),
                ],
            ))),
        )
    }

    pub fn ban_notice(reason: Option<String>) -> Activity {
        Activity::view(
            "Messaging ban",
            None,
            None,
            None,
            vec![
                Display::text("You have been banned"),
                Display::data(
                    "Reason",
                    reason.unwrap_or_else(|| "Your account has been restricted.".into()),
                    Vec::new(),
                ),
                Display::text("You can still use Orange, but you can’t send messages."),
                Display::data(
                    "Appeal",
                    "If you think this decision is a mistake, submit an appeal for \
                     the Orange moderation team to review.",
                    vec![("info", Action::open("Appeal ban", Orange::appeal_ban()))],
                ),
            ],
        )
    }

    fn appeal_ban() -> Activity {
        Activity::collect(
            "Appeal",
            vec![
                Get::string("Reason", true, Vec::new(), None),
                Get::string("Details", true, Vec::new(), None),
            ],
            Some("Your AirName and appeal details will be sent to the Orange moderation team.".into()),
            |_, _| Ok(Some(Activity::view(
                "Appeal queued",
                None,
                None,
                None,
                vec![
                    Display::text("Your submission is queued for the Orange moderation team."),
                    Display::text(
                        "Delivery requires a connection. \
                         This page will update when your submission is received.",
                    ),
                ],
            ))),
        )
    }

    pub fn terms_activity() -> Activity {
        let content = Orange::terms().unwrap_or_default().into_iter()
            .map(|(label, body)| Display::data(label, body, Vec::new())).collect();
        Activity::view(
            "Terms of Use",
            Some(Action::run("Agree", |ctx| {
                profile::Profile::accept_terms(ctx);
                Ok(None)
            })),
            None,
            None,
            content,
        )
    }
}

impl App for Orange {
    fn name() -> &'static str {"Orange"}

    fn roots(&self, ctx: &Context) -> Vec<Root> {
        vec![
            Root::icon(
                "Messages", "messages",
                messages::ChatRoom::has_unread(ctx),
                Orange::messages_root(ctx),
            ),
            Root::icon("Contacts", "group", false, Orange::contacts_root(ctx)),
            Root::avatar(
                "Profile",
                profile::Profile::me(ctx).avatar_image(),
                ctx.accounts.has_other_unread(ctx),
                Orange::profile_root(ctx),
            ),
        ]
    }

    fn terms() -> Option<Vec<(String, String)>> {
        Some(vec![
            (
                "Welcome to Orange!".into(),
                "These Terms of Use (“Terms”) govern your access to and use of Orange. If you do not agree to these Terms, do not access or use Orange.".into(),
            ),
            (
                "1. The Orange Service".into(),
                "Orange provides peer-to-peer messaging so you can connect with others through your AirName, communicate privately, participate in group conversations, and share messages and media.".into(),
            ),
            (
                "2. Your Commitments".into(),
                "Providing a safe service requires that everyone do their part. Orange has zero tolerance for objectionable content or abusive users. You cannot use Orange to share illegal, pornographic, sexually explicit, exploitative, hateful, or threatening content, or content that encourages violence. Sexual abuse or exploitation of children is strictly prohibited.\n\nYou cannot bully, harass, stalk, impersonate, scam, or spam others. You cannot evade someone’s block or continue contacting someone who has asked you to stop. You cannot use Orange for unlawful, misleading, or fraudulent purposes, interfere with its operation, or access another person’s account or information without authorization.".into(),
            ),
            (
                "3. Respect Other People’s Rights".into(),
                "You cannot share someone else’s private or confidential information, or intimate images, without permission. You must have the necessary rights to the messages and media you share, whether through ownership, permission, or applicable law.".into(),
            ),
            (
                "4. Your Content".into(),
                "We do not claim ownership of your content. You remain responsible for the content you send and share through Orange. These rules apply to direct messages and group conversations, including text, photos, videos, GIFs, and stickers.".into(),
            ),
            (
                "5. Moderation and Account Removal".into(),
                "Orange moderates its service and may disable or remove accounts that violate these Terms, engage in abusive behavior, or share objectionable content. We may also restrict access where permitted or required by law or where necessary to protect other users and the service.".into(),
            ),
            (
                "6. Your Agreement".into(),
                "For App Store versions of Orange, Apple’s Standard EULA applies alongside these rules. By selecting Agree and continue, you agree to these Terms and the applicable EULA.\nhttps://www.apple.com/legal/internet-services/itunes/dev/stdeula/".into(),
            ),
        ])
    }
}
