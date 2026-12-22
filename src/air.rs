pub use ::air::{Contract, Id, Name};
pub use air_live::{Air, Instance, Instances, traits::{DynInstance, DynInstances}};

use std::{hash::Hash, rc::Rc};

pub mod account;
pub use account::*;
pub mod media;
pub mod profile;
pub mod messages;
pub mod link;

pub type InstanceSnapshotFn = Rc<dyn Fn(&dyn DynInstance) -> Option<Id>>;
pub type InstanceSource = (Box<dyn DynInstances>, Option<InstanceSnapshotFn>);

pub trait WatchInstances<C: Contract + Hash> {
    fn watch(self, filter: impl Fn(&C) -> bool + 'static) -> InstanceSource;
}

impl<C: Contract + Hash> WatchInstances<C> for Instances<C> {
    fn watch(self, filter: impl Fn(&C) -> bool + 'static) -> InstanceSource {
        (self.boxed(), Some(Rc::new(move |instance| {
            let pending = instance.pending();
            let value = pending.value().downcast_ref::<C>().unwrap();
            filter(value).then(|| Id::hash(value))
        })))
    }
}
