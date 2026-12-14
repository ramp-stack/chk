use prism::events::DynEvent;
use ptsd::navigation::NavigationEvent;

use crate::accounts::AccountEvent;
use crate::air::link::DeviceLink;
use crate::design_system::{Callback, Header, PageCallbacks};
use crate::{Bumper, Context, Display, FormComplete, Input, Item, Offset, Page, PageView, Theme, Watching};

impl Page {
    pub fn scan_device_link(app: String, theme: &Theme) -> Page {
        let theme = theme.clone();
        Page::Content {
            header: Header::stack("Link to device", None),
            items: vec![Item::Input(Input::qr_code_scanner(
                "Scan the Link to device code shown in My Profile on your other device.", None,
                Box::new(move |ctx: &mut Context, value: String| {
                    FormComplete::Replace(Box::new(Page::device_link(
                        DeviceLink::receive(ctx.air.clone(), &value, app.clone()),
                    ))).run(ctx, &theme);
                }),
            ))],
            bumper: Bumper::None, offset: Offset::Center, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn device_link(link: DeviceLink) -> Page {
        Page::Refreshing(Box::new(Watching::new(link, |_: &mut Context, theme: &Theme, link: DeviceLink| {
            let items = match link.code() {
                Some(code) => vec![Item::Display(Display::qr_code(&code, "Scan to link your profile."))],
                None => {
                    let mut items = vec![];
                    if theme.image("device-linking").is_some() {
                        items.push(Item::Display(Display::image("device-linking", 280.0)));
                    }
                    items.push(Item::Display(Display::instructions("Linking profile...")));
                    items
                }
            };
            Page::Content {
                header: Header::stack("Link to device", None), items,
                bumper: Bumper::None, offset: Offset::Center,
                lifecycle: Some(Box::new(move |
                    _: &mut Context, _: &Theme, _: Option<Box<dyn Callback>>, _: usize,
                | -> PageCallbacks {
                    let leaving = link.clone();
                    let on_event = Box::new(move |_: &mut Context, _: &mut PageView, event: &dyn DynEvent| {
                        if event.is::<NavigationEvent>() {leaving.cancel();}
                        false
                    });
                    let link = link.clone();
                    (Some(on_event), Some(Box::new(move |ctx: &mut Context| {
                        if !link.active(ctx.air.me()) {return;}
                        if link.completed() {ctx.emit(NavigationEvent::Pop);}
                        else if link.credentials().is_some() {ctx.emit(AccountEvent::Import(link.clone()));}
                    })), None)
                })),
                identity: None, reveal_child: None, edge_to_edge: false,
            }
        })))
    }
}
