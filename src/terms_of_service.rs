use prism::air::Instance;
use prism::drawable::{Drawable, Instruction, LayoutTree, Offset as DrawOffset, Rect};
use prism::events::{DynEvent, ListenCallback, ListenFuture};

use std::{any::Any, rc::Rc};

use crate::design_system::{Footer, Header};
use crate::profiles::{Profile, ProfileAction};
use crate::{
    Accounts, Action, App, Application, Bumper, Context, Display, Flow, Icons, Invitations,
    Item, Offset, Page, PageType, Root, RootInfo, Theme,
};

pub struct TermsOfService<A: App> {
    inner: Box<dyn Drawable>,
    app: Option<Rc<A>>,
    profile: Instance<Profile>,
    invitations: Option<Invitations<A::Invitation>>,
}

impl<A: App> TermsOfService<A> {
    pub fn build(ctx: &mut Context, app: A, invitations: Option<Invitations<A::Invitation>>) -> Box<dyn Drawable> {
        if let Some(terms) = app.terms() {
            let profile = Profile::me(ctx);
            if !TermsOfService::<A>::accepted(ctx, &profile) {
                let theme = app.theme();
                ctx.set_resource(theme.clone());
                let page = TermsOfService::<A>::page(ctx, profile.clone(), terms);
                let root = RootInfo::icon(ctx, &theme, Icons::Info, "Terms", page, false);
                return Box::new(TermsOfService {
                    inner: theme.interface(ctx, vec![root], None), app: Some(Rc::new(app)),
                    profile, invitations,
                });
            }
        }
        Application::<A>::interface(&app, ctx, invitations)
    }

    pub fn accepted(ctx: &Context, profile: &Instance<Profile>) -> bool {
        let current = profile.pending();
        current.name == Some(ctx.air.me()) && current.terms_of_service_accepted
    }

    pub fn page(ctx: &Context, mut profile: Instance<Profile>, terms: Vec<(String, String)>) -> Root {
        let accounts = Accounts::get(ctx).filter(|accounts| accounts.can_switch());
        let agree = Action::custom(move |ctx: &mut Context, _: &Theme| {
            let current = profile.pending();
            let can_accept = current.name == Some(ctx.air.me()) && !current.terms_of_service_accepted;
            drop(current);
            if can_accept {profile.send(ProfileAction::AcceptTermsOfService);}
        });
        let items = terms.into_iter().flat_map(|(title, terms)| {
            [Item::Display(Display::label(&title)), Item::Display(Display::text(&terms))]
        }).collect();
        let action = accounts.as_ref().map(|accounts| {
            let accounts = accounts.clone();
            (Icons::Accounts, Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                Flow::new(vec![accounts.picker(ctx)])
            }).get())
        });
        let badge = accounts.map(|accounts| accounts.badge(ctx)).unwrap_or(false.into());
        Root(Page::Static(Box::new(PageType::Content {
            header: Header::Home {title: "Terms of Service".into(), badge, action},
            items, bumper: Bumper::Footer(Footer::home(
                Some(("Agree and continue".into(), agree.get())), None,
            )), offset: Offset::Start,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        })))
    }

    pub fn continue_if_accepted(&mut self, ctx: &mut Context) {
        let accepted = TermsOfService::<A>::accepted(ctx, &self.profile);
        if accepted && let Some(app) = self.app.take() {
            self.inner = Application::<A>::interface(&app, ctx, self.invitations.take());
        }
    }
}

impl<A: App> Clone for TermsOfService<A> {
    fn clone(&self) -> TermsOfService<A> {
        TermsOfService {
            inner: self.inner.clone(), app: self.app.clone(),
            profile: self.profile.clone(),
            invitations: self.invitations.clone(),
        }
    }
}

impl<A: App> std::fmt::Debug for TermsOfService<A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("TermsOfService").field("waiting_for_terms", &self.app.is_some()).finish()
    }
}

impl<A: App> Drawable for TermsOfService<A> {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn viewport(&mut self, layout: &LayoutTree, offset: DrawOffset, bound: Rect) {
        self.inner.viewport(layout, offset, bound);
    }
    fn draw(&self, layout: &LayoutTree, offset: DrawOffset, bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        self.inner.event(ctx, layout, event);
        self.continue_if_accepted(ctx);
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            if self.app.is_some() && self.profile.pending().terms_of_service_accepted {
                return Box::new(|target: &mut dyn Any, ctx: &mut Context| {
                    target.downcast_mut::<TermsOfService<A>>().unwrap().continue_if_accepted(ctx);
                }) as ListenCallback;
            }
            let waiting = self.app.is_some();
            tokio::select! {
                biased;
                _ = self.profile.next(), if waiting => {
                    Box::new(|target: &mut dyn Any, ctx: &mut Context| {
                        target.downcast_mut::<TermsOfService<A>>().unwrap().continue_if_accepted(ctx);
                    }) as ListenCallback
                }
                callback = self.inner.as_mut().changed() => {
                    Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                        let target = target.downcast_mut::<TermsOfService<A>>().unwrap();
                        callback(target.inner.as_mut().as_any_mut(), ctx);
                        target.continue_if_accepted(ctx);
                    }) as ListenCallback
                }
            }
        })
    }
}

