use prism::events::DynEvent;
use ptsd::navigation::NavigationEvent;

use crate::accounts::ProfileVisibility;
use crate::air::link::DeviceLink;
use crate::design_system::{Header, PageCallbacks};
use crate::{Action, Bumper, Context, Display, FormComplete, Input, Item, NavFn, Offset, Page, PageView, Theme};

impl DeviceLink {
    pub fn error_page(message: &str) -> Page {
        Page::display("Unable to link device", vec![Display::instructions(message)],
            None, Bumper::Done, Offset::Center)
    }

    pub fn show(ctx: &mut Context, visibility: ProfileVisibility, app: String) -> Page {
        match DeviceLink::offer(ctx.air.clone(), visibility, app) {
            Ok(link) => link.page(),
            Err(message) => DeviceLink::error_page(&message),
        }
    }

    pub fn scan(app: String, theme: &Theme) -> Page {
        let theme = theme.clone();
        let on_find = Box::new(move |ctx: &mut Context, value: String| {
            let page = match DeviceLink::receive(ctx.air.clone(), &value, app.clone()) {
                Ok(link) => link.page(),
                Err(message) => {
                    let app = app.clone();
                    Page::display(
                        "Unable to link device", vec![Display::instructions(&message)], None,
                        Bumper::custom("Scan again", Action::custom(move |ctx: &mut Context, theme: &Theme| {
                            FormComplete::Replace(Box::new(DeviceLink::scan(app.clone(), theme))).run(ctx, theme);
                        })), Offset::Center,
                    )
                }
            };
            FormComplete::Replace(Box::new(page)).run(ctx, &theme);
        });
        Page::content("Link to device", vec![Item::Input(Input::qr_code_scanner(
            "Scan the Link to device code shown in My Profile on your other device.", None, on_find,
        ))], None, Bumper::None, Offset::Center)
    }

    pub fn page(&self) -> Page {
        Page::watching(self.clone(), |_: &mut Context, theme: &Theme, link: DeviceLink| link.view(theme))
    }

    pub fn view(&self, theme: &Theme) -> Page {
        if let Some(error) = self.error() {return DeviceLink::error_page(&error);}
        let items = if self.receiving() {
            let mut items = vec![];
            if theme.image("device-linking").is_some() {
                items.push(Item::Display(Display::image("device-linking", 280.0)));
            }
            items.push(Item::Display(Display::instructions("Linking profile...")));
            items
        } else {
            vec![Item::Display(Display::qr_code(&self.code(), "Scan to link your profile."))]
        };
        let link = self.clone();
        Page::Content {
            header: Header::stack("Link to device", None), items,
            bumper: Bumper::None, offset: Offset::Center,
            lifecycle: Some(Box::new(move |
                _: &mut Context, _: &Theme, _: Option<NavFn>, _: usize,
            | -> PageCallbacks {
                let leaving = link.clone();
                let on_event = Box::new(move |_: &mut Context, _: &mut PageView, event: &dyn DynEvent| {
                    if event.is::<NavigationEvent>() {leaving.cancel();}
                    false
                });
                let link = link.clone();
                (Some(on_event), Some(Box::new(move |ctx: &mut Context| link.activate(ctx))), None)
            })),
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }
}
