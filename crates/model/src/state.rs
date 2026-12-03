use std::{
    any::{Any, TypeId},
    fmt::Debug,
};

trait Entry: Any + Debug {}
impl<T: Any + Debug> Entry for T {}

// Most actors have no private content state. The few occupied slots are found by type.
#[derive(Debug, Default)]
pub struct ContentState(Vec<Box<dyn Entry>>);

impl ContentState {
    pub(crate) fn has_other_types(&self, supported: &[TypeId]) -> bool {
        self.0
            .iter()
            .any(|entry| !supported.contains(&(entry.as_ref() as &dyn Any).type_id()))
    }

    pub fn get<T: Any>(&self) -> Option<&T> {
        self.0
            .iter()
            .find_map(|entry| (entry.as_ref() as &dyn Any).downcast_ref())
    }

    pub fn get_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.0
            .iter_mut()
            .find_map(|entry| (entry.as_mut() as &mut dyn Any).downcast_mut())
    }

    pub fn insert<T: Any + Debug>(&mut self, value: T) {
        if let Some(entry) = self.get_mut::<T>() {
            *entry = value;
        } else {
            self.0.push(Box::new(value));
        }
    }

    pub fn get_or_default<T: Any + Debug + Default>(&mut self) -> &mut T {
        let index = self
            .0
            .iter()
            .position(|entry| (entry.as_ref() as &dyn Any).is::<T>())
            .unwrap_or_else(|| {
                self.0.push(Box::<T>::default());
                self.0.len() - 1
            });
        (self.0[index].as_mut() as &mut dyn Any)
            .downcast_mut()
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::ContentState;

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
    }
}
