use prism::Context;
use prism::air::{Contract, Id, Instance, Instances};

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::future::{Future, poll_fn, ready};
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll, Waker};

use crate::design_system::Theme;
use crate::{PageBuilder, PageType};

type ContractUpdate<'a, C> = Pin<Box<dyn Future<Output = Option<Instance<C>>> + 'a>>;
type WatchUpdate<W> = Pin<Box<dyn Future<Output = (Option<()>, W)>>>;

pub trait Watcher: Debug + Clone + 'static {
    type Output;
    fn next(&mut self) -> impl Future<Output = Option<()>>;
    fn get(&mut self, ctx: &mut Context) -> Self::Output;
    fn observe(&mut self, ctx: &mut Context) -> (Self::Output, WatchUpdate<Self>) {
        self.get(ctx);
        let mut watcher = self.clone();
        // Prime deferred subscriptions before the final snapshot and retain them while hidden.
        let mut pending = Box::pin(async move {(watcher.next().await, watcher)});
        let pending: WatchUpdate<Self> =
            match pending.as_mut().poll(&mut TaskContext::from_waker(Waker::noop())) {
                Poll::Ready(update) => Box::pin(ready(update)), Poll::Pending => pending,
            };
        (self.get(ctx), pending)
    }
}
impl<C: Contract> Watcher for ContractWatch<C> {
    type Output = Instance<C>;
    async fn next(&mut self) -> Option<()> {self.0.next().await; Some(())}
    fn get(&mut self, _ctx: &mut Context) -> Instance<C> {
        drop(self.0.pending());
        self.0.clone()
    }
}
impl<C: Contract> Watcher for ListWatch<C> {
    type Output = Vec<Instance<C>>;
    async fn next(&mut self) -> Option<()> {
        let instances = self.instances.as_mut()?;
        let added = {
            let mut waits: Vec<ContractUpdate<'_, C>> = self.current.get_mut().values_mut()
                .map(|instance| Box::pin(async move {instance.next().await; None})
                    as ContractUpdate<'_, C>).collect();
            waits.push(Box::pin(async move {Some(instances.next().await)}));
            poll_fn(|cx| {
                for wait in &mut waits {
                    if let Poll::Ready(update) = wait.as_mut().poll(cx) {
                        return Poll::Ready(update);
                    }
                }
                Poll::Pending
            }).await
        };
        if let Some(instance) = added {self.current.get_mut().entry(instance.id()).or_insert(instance);}
        Some(())
    }
    fn get(&mut self, ctx: &mut Context) -> Vec<Instance<C>> {
        self.instances.get_or_insert_with(|| ctx.air.instances::<C>());
        self.snapshot()
    }
}

macro_rules! impl_watcher_for_tuple {
    ($first:ident => $first_value:ident, $($w:ident => $value:ident),+) => {
        impl_watcher_for_tuple!(@impl $first => $first_value, $($w => $value),+);
        impl_watcher_for_tuple!($($w => $value),+);
    };
    ($last:ident => $value:ident) => {};
    (@impl $($w:ident => $value:ident),+) => {
        impl<$($w: Watcher),+> Watcher for ($($w,)+) {
            type Output = ($($w::Output,)+);
            async fn next(&mut self) -> Option<()> {
                let ($($value,)+) = self;
                let mut waits: Vec<Pin<Box<dyn Future<Output = Option<()>> + '_>>> = vec![
                    $(Box::pin($value.next()),)+
                ];
                poll_fn(|cx| {
                    let mut index = 0;
                    while index < waits.len() {
                        match waits[index].as_mut().poll(cx) {
                            Poll::Ready(Some(())) => return Poll::Ready(Some(())),
                            Poll::Ready(None) => {drop(waits.swap_remove(index));}
                            Poll::Pending => {index += 1;}
                        }
                    }
                    if waits.is_empty() {Poll::Ready(None)} else {Poll::Pending}
                }).await
            }
            fn get(&mut self, ctx: &mut Context) -> ($($w::Output,)+) {
                let ($($value,)+) = self;
                ($($value.get(ctx),)+)
            }
        }
    };
}
impl_watcher_for_tuple!(A => a, B => b, C => c, D => d);

#[derive(Debug, Clone)]
pub struct ContractWatch<C: Contract>(Instance<C>);
impl<C: Contract> ContractWatch<C> {
    pub fn new(instance: Instance<C>) -> Self {Self(instance)}
}

#[derive(Debug)]
pub struct ListWatch<C: Contract> {
    instances: Option<Instances<C>>,
    current: RefCell<BTreeMap<Id, Instance<C>>>,
}
impl<C: Contract> ListWatch<C> {
    pub fn new(instances: Instances<C>) -> Self {
        let current = RefCell::new(instances.list().into_iter().collect());
        ListWatch {instances: Some(instances), current}
    }

    /// Refresh membership and establish the baseline for subsequent changes.
    pub fn snapshot(&self) -> Vec<Instance<C>> {
        let Some(instances) = &self.instances else {return vec![];};
        let instances = instances.list();
        let mut current = self.current.borrow_mut();
        current.retain(|id, _| instances.contains_key(id));
        for (id, instance) in instances {current.entry(id).or_insert(instance);}
        current.values().map(|instance| {
            drop(instance.pending());
            instance.clone()
        }).collect()
    }
}
impl<C: Contract> Default for ListWatch<C> {
    fn default() -> Self {ListWatch {instances: None, current: RefCell::new(BTreeMap::new())}}
}
impl<C: Contract> Clone for ListWatch<C> {
    fn clone(&self) -> Self {
        let instances = self.instances.clone();
        let current = instances.as_ref().map(|instances| instances.list().into_iter().collect())
            .unwrap_or_default();
        ListWatch {instances, current: RefCell::new(current)}
    }
}

pub struct Watching<W: Watcher, F> {
    watcher: W,
    builder: F,
    pending: Option<Pin<Box<dyn Future<Output = Option<()>>>>>,
}
impl<W: Watcher, F> Watching<W, F> {
    pub fn new(watcher: W, builder: F) -> Self {Self {watcher, builder, pending: None}}
}
impl<W: Watcher, F: Clone> Clone for Watching<W, F> {
    fn clone(&self) -> Self {
        Self {
            watcher: self.watcher.clone(), builder: self.builder.clone(),
            pending: Some(Box::pin(ready(Some(())))),
        }
    }
}
impl<W: Watcher, F> Debug for Watching<W, F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Watching").field(&self.watcher).finish()
    }
}
impl<W: Watcher, F: FnMut(&mut Context, &Theme, W::Output) -> PageType + Clone + 'static>
    PageBuilder for Watching<W, F> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {
        Box::pin(async {
            let update = self.pending.as_mut()?.await;
            self.pending = None;
            update
        })
    }
    fn build(&mut self, ctx: &mut Context, theme: &Theme) -> PageType {
        self.pending = None;
        let (value, pending) = self.watcher.observe(ctx);
        self.pending = Some(Box::pin(async move {pending.await.0}));
        (self.builder)(ctx, theme, value)
    }
}
