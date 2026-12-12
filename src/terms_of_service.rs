use prism::air::{Instance, Name};
use ptsd::utils::Callback;

use crate::design_system::{Footer, Header, PageCallbacks};
use crate::profiles::{Profile, ProfileAction};
use crate::{Accounts, Action, Bumper, Context, Display, Icons, Item, Offset, Page, PageType, PageView, Theme};

pub struct TermsOfService;

impl TermsOfService {
    pub fn page(ctx: &Context, profile: Instance<Profile>, terms: Vec<(String, String)>, on_accepted: Box<dyn Callback>) -> Page {
        let owner = ctx.air.me();

        let mut items = Vec::new();
        for (title, text) in terms {
            items.push(Item::Display(Display::label(&title)));
            items.push(Item::Display(Display::text(&text)));
        }

        let accounts = Accounts::get(ctx).filter(|accounts| accounts.can_switch());
        let header = Header::Home {
            title: "Terms of Service".into(),
            action: accounts.as_ref().map(|accounts| (Icons::Accounts, accounts.picker_action(|_, _| false.into()).get())),
            badge: false.into(),
        };

        let mut accepting = profile.clone();
        let agree = Action::custom(move |ctx: &mut Context, _: &Theme| {
            if ctx.air.me() != owner {return;}
            let current = accepting.pending();
            if current.name != Some(owner) || current.terms_of_service_accepted {return;}
            drop(current);
            accepting.send(ProfileAction::AcceptTermsOfService);
        });
        let footer = Footer::home(Some(("Agree and continue".into(), agree.get())), None);

        let on_create = move |page: &mut PageView, _: &mut Context| {
            let mut profile = profile;
            let wait_for_acceptance = async move {
                while !TermsOfService::accepted(&profile, owner) {profile.next().await;}
            };
            page.spawn(wait_for_acceptance, move |ctx, _, ()| {
                if ctx.air.me() == owner {(on_accepted.clone())(ctx);}
            });
        };
        let lifecycle = Box::new(move |_: &mut Context, _: &Theme, _: Option<crate::NavFn>, _: usize| -> PageCallbacks {
            (None, None, Some(Box::new(on_create.clone())))
        });

        Page::from(PageType::Content {
            header, items, bumper: Bumper::Footer(footer), offset: Offset::Start,
            lifecycle: Some(lifecycle), identity: None, reveal_child: None, edge_to_edge: false,
        })
    }

    pub fn accepted(profile: &Instance<Profile>, owner: Name) -> bool {
        let current = profile.pending();
        current.name == Some(owner) && current.terms_of_service_accepted
    }
}
