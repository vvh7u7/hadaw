use std::collections::HashMap;

use super::{DeviceId, DeviceInfo};

#[derive(Debug)]
pub struct DeviceRegistry {
    devices: HashMap<DeviceId, DeviceInfo>,
    next_id: u64,
}

impl DeviceRegistry {
    pub fn new() -> Self {
        Self {
            devices: HashMap::new(),
            next_id: 1,
        }
    }

    pub fn register(&mut self, info: DeviceInfo) -> Result<DeviceId, &'static str> {
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or("Device ID limit reached")?;

        let id = DeviceId(self.next_id);

        self.devices.insert(id, info);
        self.next_id = next_id;

        Ok(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (DeviceId, &DeviceInfo)> {
        self.devices.iter().map(|(id, info)| (*id, info))
    }

    pub fn get(&self, id: DeviceId) -> Option<&DeviceInfo> {
        self.devices.get(&id)
    }

    pub fn remove(&mut self, id: DeviceId) -> Option<DeviceInfo> {
        self.devices.remove(&id)
    }

    pub fn contains(&self, id: DeviceId) -> bool {
        self.devices.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.devices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }
}

impl Default for DeviceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// Tests by: ChatGPT )))
#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceKind;

    fn create_test_device(name: &str) -> DeviceInfo {
        DeviceInfo::new(name, "HaDAW", DeviceKind::Instrument)
    }

    #[test]
    fn registry_starts_empty() {
        let registry = DeviceRegistry::new();

        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
    }

    #[test]
    fn register_assigns_unique_ids() {
        let mut registry = DeviceRegistry::new();

        let first = registry.register(create_test_device("Synth")).unwrap();
        let second = registry.register(create_test_device("Sampler")).unwrap();

        assert_ne!(first, second);
        assert_eq!(first, DeviceId(1));
        assert_eq!(second, DeviceId(2));
    }

    #[test]
    fn registered_device_can_be_found() {
        let mut registry = DeviceRegistry::new();

        let id = registry.register(create_test_device("Synth")).unwrap();

        let device = registry.get(id).unwrap();

        assert_eq!(device.name, "Synth");
        assert_eq!(device.manufacturer, "HaDAW");
        assert_eq!(device.kind, DeviceKind::Instrument);
    }

    #[test]
    fn remove_deletes_device() {
        let mut registry = DeviceRegistry::new();

        let id = registry.register(create_test_device("Synth")).unwrap();

        let removed = registry.remove(id);

        assert!(removed.is_some());
        assert!(!registry.contains(id));
        assert!(registry.is_empty());
    }

    #[test]
    fn removed_id_is_not_reused() {
        let mut registry = DeviceRegistry::new();

        let first = registry.register(create_test_device("Synth")).unwrap();
        registry.remove(first);

        let second = registry.register(create_test_device("Sampler")).unwrap();

        assert_eq!(second, DeviceId(2));
    }

    #[test]
    fn registry_rejects_id_overflow() {
        let mut registry = DeviceRegistry::new();

        registry.next_id = u64::MAX;

        let result = registry.register(create_test_device("Synth"));

        assert_eq!(result, Err("Device ID limit reached"));
        assert!(registry.is_empty());
        assert_eq!(registry.next_id, u64::MAX);
    }
}
