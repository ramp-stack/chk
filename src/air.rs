pub use ::air::{Contract, Id, Name};
pub use air_live::{Air, Instance, Instances, traits::{DynInstance, DynInstances}};
use futures::future::{LocalBoxFuture, select_all};

use std::{collections::HashMap, hash::Hash, rc::Rc};

use crate::Context;

pub mod account;
pub use account::*;
pub mod media;
pub mod profile;
pub mod messages;
pub mod link;

pub type InstanceSnapshotFn = Rc<dyn Fn(&dyn DynInstance) -> Option<Id>>;

pub trait WatchInstances<C: Contract + Hash> {
    fn watch_all(self) -> (Box<dyn DynInstances>, Option<InstanceSnapshotFn>);
    fn watch_instances(self, ids: Vec<Id>) -> (Box<dyn DynInstances>, Option<InstanceSnapshotFn>);
    fn watch(self, filter: impl Fn(&C) -> bool + 'static) -> (Box<dyn DynInstances>, Option<InstanceSnapshotFn>);
}

impl<C: Contract + Hash> WatchInstances<C> for Instances<C> {
    fn watch_all(self) -> (Box<dyn DynInstances>, Option<InstanceSnapshotFn>) {(self.boxed(), None)}

    fn watch_instances(self, ids: Vec<Id>) -> (Box<dyn DynInstances>, Option<InstanceSnapshotFn>) {
        (self.boxed(), Some(Rc::new(move |instance| {
            if !ids.contains(&instance.id()) {return None;}
            let notifications = (instance.notifications_enabled(), instance.notifications_muted());
            let pending = instance.pending();
            Some(Id::hash(&(pending.value().downcast_ref::<C>().unwrap(), notifications)))
        })))
    }

    fn watch(self, filter: impl Fn(&C) -> bool + 'static) -> (Box<dyn DynInstances>, Option<InstanceSnapshotFn>) {
        (self.boxed(), Some(Rc::new(move |instance| {
            let pending = instance.pending();
            let value = pending.value().downcast_ref::<C>().unwrap();
            filter(value).then(|| Id::hash(value))
        })))
    }
}

impl Context {
    pub fn refresh_instances(sources: &mut [(
        Box<dyn DynInstances>, Option<InstanceSnapshotFn>,
        HashMap<Id, (Box<dyn DynInstance>, Option<Id>)>,
    )]) -> bool {
        let mut changed = false;
        for (catalog, snapshot, known) in sources {
            let instances = catalog.list();
            changed |= snapshot.is_none();
            known.retain(|id, _| {
                let present = instances.contains_key(id);
                changed |= !present;
                present
            });
            for (id, instance) in instances {
                let present = known.contains_key(&id);
                let (instance, previous) = known.entry(id).or_insert((instance, None));
                let revision = match snapshot {
                    Some(snapshot) => match snapshot(instance.as_ref()) {
                        Some(revision) => Some(revision),
                        None => {
                            known.remove(&id);
                            changed |= present;
                            continue;
                        }
                    },
                    None => {
                        drop(instance.pending());
                        None
                    }
                };
                changed |= !present || *previous != revision;
                *previous = revision;
            }
        }
        changed
    }

    pub async fn next_instances(sources: &mut [(
        Box<dyn DynInstances>, Option<InstanceSnapshotFn>,
        HashMap<Id, (Box<dyn DynInstance>, Option<Id>)>,
    )]) -> bool {
        if sources.is_empty() {return std::future::pending().await;}
        {
            let mut waits: Vec<LocalBoxFuture<'_, ()>> = Vec::new();
            for (catalog, _, known) in sources.iter_mut() {
                for (instance, _) in known.values_mut() {
                    waits.push(Box::pin(async move {instance.next_snapshot().await;}));
                }
                waits.push(Box::pin(async move {catalog.next().await;}));
            }
            select_all(waits).await;
        }
        Context::refresh_instances(sources)
    }
}
