use ptsd::navigation::NavigationEvent;

use crate::accounts::{AccountEvent, ProfileVisibility};
use crate::air::link::{DeviceLink, LinkOpened};
use crate::design_system::{Header, PageCallbacks, PageLifecycle};
use crate::{Action, Bumper, Context, Display, FormComplete, Input, Item, NavFn, Offset, Page, Theme};

impl DeviceLink {
    pub fn error(message: &str) -> Page {
        Page::display("Unable to link device", vec![Display::instructions(message)],
            None, Bumper::Done, Offset::Center)
    }

    pub fn show(ctx: &mut Context, visibility: ProfileVisibility, app: String) -> Page {
        match DeviceLink::offer(ctx.air.clone(), visibility, app) {
            Ok(link) => link.page(),
            Err(message) => DeviceLink::error(&message),
        }
    }

    pub fn scan(app: String, theme: &Theme) -> Page {
        let theme = theme.clone();
        let on_find = Box::new(move |ctx: &mut Context, value: String| {
            match DeviceLink::receive(ctx.air.clone(), &value, app.clone()) {
                Ok(link) => ctx.emit(LinkOpened(link)),
                Err(message) => {
                    let app = app.clone();
                    FormComplete::Replace(Box::new(Page::display(
                        "Unable to link device", vec![Display::instructions(&message)], None,
                        Bumper::custom("Scan again", Action::custom(move |ctx: &mut Context, theme: &Theme| {
                            FormComplete::Replace(Box::new(DeviceLink::scan(app.clone(), theme))).run(ctx, theme);
                        })), Offset::Center,
                    ))).run(ctx, &theme);
                }
            }
        });
        Page::content("Link to device", vec![Item::Input(Input::qr_code_scanner(
            "Scan the Link to device code shown in My Profile on your other device.", None, on_find,
        ))], None, Bumper::None, Offset::Center)
    }

    pub fn page(&self) -> Page {
        Page::watching(self.clone(), |ctx: &mut Context, theme: &Theme, link: DeviceLink| {
            let lifecycle = (!link.receiving()).then(|| {
                let link = link.clone();
                Box::new(move |
                    _: &mut Context, _: &Theme, _: Option<NavFn>, _: usize,
                | -> PageCallbacks {
                    let link = link.clone();
                    let on_show = Box::new(move |ctx: &mut Context| {
                        if !link.active() || link.owner() != ctx.air.me() {return;}
                        if link.completed() {
                            ctx.emit(NavigationEvent::Pop);
                            return;
                        }
                        ctx.emit(LinkOpened(link.clone()));
                    });
                    (None, Some(on_show), None)
                }) as Box<dyn PageLifecycle>
            });
            link.view(ctx, theme, lifecycle)
        })
    }

    pub fn loading_page(theme: &Theme) -> Page {
        let mut items = Vec::new();
        if theme.image("device-linking").is_some() {
            items.push(Item::Display(Display::image("device-linking", 280.0)));
        }
        items.push(Item::Display(Display::instructions("Linking profile...")));
        Page::Content {
            header: Header::home("Link to device", None), items,
            bumper: Bumper::None, offset: Offset::Center,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn view(&self, ctx: &mut Context, theme: &Theme, lifecycle: Option<Box<dyn PageLifecycle>>) -> Page {
        let ready = match self.transfer(ctx) {
            Ok(ready) => ready,
            Err(message) => return Page::display(
                "Unable to link device", vec![Display::instructions(&message)], None,
                Bumper::Done, Offset::Center,
            ),
        };
        if self.receiving() {
            if ready {ctx.emit(AccountEvent::Import(self.clone()));}
            return DeviceLink::loading_page(theme);
        }
        Page::Content {
            header: Header::stack("Link to device", None),
            items: vec![Item::Display(Display::qr_code(
                &self.code(), "Scan to link your profile.",
            ))],
            bumper: Bumper::None, offset: Offset::Center, lifecycle,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }
}
