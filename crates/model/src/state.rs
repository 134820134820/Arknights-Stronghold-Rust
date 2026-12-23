use std::{
    any::{Any, TypeId},
    fmt::Debug,
};

trait Entry: Any + Debug {}
impl<T: Any + Debug> Entry for T {}

// A missing optional hook is common on every frame. Compare the concrete
// type IDs inline and dereference the trait object only for the matching slot.
struct Slot {
    kind: TypeId,
    value: Box<dyn Entry>,
}

impl Slot {
    fn new<T: Any + Debug>(value: T) -> Self {
        Self {
            kind: TypeId::of::<T>(),
            value: Box::new(value),
        }
    }
}

impl Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.value.fmt(f)
    }
}

// Most actors have no private content state. The few occupied slots are found by type.
#[derive(Debug, Default)]
pub struct ContentState(Vec<Slot>);

impl ContentState {
    pub(crate) fn has_other_types(&self, supported: &[TypeId]) -> bool {
        self.0.iter().any(|slot| !supported.contains(&slot.kind))
    }

    fn index<T: Any>(&self) -> Option<usize> {
        self.0
            .iter()
            .position(|slot| slot.kind == TypeId::of::<T>())
    }

    pub fn get<T: Any>(&self) -> Option<&T> {
        let i = self.index::<T>()?;
        (self.0[i].value.as_ref() as &dyn Any).downcast_ref()
    }

    pub fn get_mut<T: Any>(&mut self) -> Option<&mut T> {
        let i = self.index::<T>()?;
        (self.0[i].value.as_mut() as &mut dyn Any).downcast_mut()
    }

    pub fn insert<T: Any + Debug>(&mut self, value: T) {
        if let Some(entry) = self.get_mut::<T>() {
            *entry = value;
        } else {
            self.0.push(Slot::new(value));
        }
    }

    pub fn get_or_default<T: Any + Debug + Default>(&mut self) -> &mut T {
        let index = self.index::<T>().unwrap_or_else(|| {
            self.0.push(Slot::new(T::default()));
            self.0.len() - 1
        });
        (self.0[index].value.as_mut() as &mut dyn Any)
            .downcast_mut()
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::ContentState;
    use std::any::TypeId;

    #[test]
    fn content_state_keeps_one_slot_per_type() {
        let mut state = ContentState::default();
        assert!(state.get::<u32>().is_none());
        *state.get_or_default::<u32>() = 7;
        state.insert(String::from("unit"));
        state.insert(9_u32);
        assert_eq!(state.get::<u32>(), Some(&9));
        assert_eq!(state.get::<String>().map(String::as_str), Some("unit"));
        assert_eq!(state.0.len(), 2);
        let supported = [TypeId::of::<u32>(), TypeId::of::<String>()];
        assert!(state.has_other_types(&supported[..1]));
        assert!(!state.has_other_types(&supported));
        assert_eq!(format!("{state:?}"), r#"ContentState([9, "unit"])"#);
    }
}
