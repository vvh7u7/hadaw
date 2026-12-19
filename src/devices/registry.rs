use std::collections::HashMap;
use std::fmt;

use super::{Device, DeviceId};

pub struct DeviceRegistry {
    devices: HashMap<DeviceId, Box<dyn Device>>,
    next_id: u64,
}

impl DeviceRegistry {
    pub fn new() -> Self {
        Self {
            devices: HashMap::new(),
            next_id: 1,
        }
    }

    pub fn register<D: Device + 'static>(&mut self, device: D) -> Result<DeviceId, &'static str> {
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or("Device ID limit reached")?;

        let id = DeviceId(self.next_id);

        self.devices.insert(id, Box::new(device));
        self.next_id = next_id;

        Ok(id)
    }

    pub fn get(&self, id: DeviceId) -> Option<&dyn Device> {
        self.devices.get(&id).map(Box::as_ref)
    }

    pub fn get_mut(&mut self, id: DeviceId) -> Option<&mut (dyn Device + '_)> {
        match self.devices.get_mut(&id) {
            Some(device) => Some(device.as_mut()),
            None => None,
        }
    }

    pub fn remove(&mut self, id: DeviceId) -> Option<Box<dyn Device>> {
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

    pub fn iter(&self) -> impl Iterator<Item = (DeviceId, &dyn Device)> {
        self.devices
            .iter()
            .map(|(id, device)| (*id, device.as_ref()))
    }
}

impl Default for DeviceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// Custom Debug implementation because dyn Device does not require Debug.
impl fmt::Debug for DeviceRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let devices: Vec<_> = self
            .devices
            .iter()
            .map(|(id, device)| (*id, device.info()))
            .collect();

        f.debug_struct("DeviceRegistry")
            .field("devices", &devices)
            .field("next_id", &self.next_id)
            .finish()
    }
}


// Tests
#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::OscillatorDevice;

    fn create_test_device() -> OscillatorDevice {
        OscillatorDevice::new()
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

        let first = registry.register(create_test_device()).unwrap();
        let second = registry.register(create_test_device()).unwrap();

        assert_ne!(first, second);
        assert_eq!(first, DeviceId(1));
        assert_eq!(second, DeviceId(2));
    }

    #[test]
    fn registered_device_can_be_found() {
        let mut registry = DeviceRegistry::new();

        let id = registry.register(create_test_device()).unwrap();
        let device = registry.get(id).unwrap();

        assert_eq!(device.info().name, "Oscillator");
        assert_eq!(device.info().manufacturer, "HaDAW");
    }

    #[test]
    fn remove_deletes_device() {
        let mut registry = DeviceRegistry::new();

        let id = registry.register(create_test_device()).unwrap();
        let removed = registry.remove(id);

        assert!(removed.is_some());
        assert!(!registry.contains(id));
        assert!(registry.is_empty());
    }

    #[test]
    fn removed_id_is_not_reused() {
        let mut registry = DeviceRegistry::new();

        let first = registry.register(create_test_device()).unwrap();
        registry.remove(first);

        let second = registry.register(create_test_device()).unwrap();

        assert_eq!(second, DeviceId(2));
    }

    #[test]
    fn registry_rejects_id_overflow() {
        let mut registry = DeviceRegistry::new();

        registry.next_id = u64::MAX;

        let result = registry.register(create_test_device());

        assert_eq!(result, Err("Device ID limit reached"));
        assert!(registry.is_empty());
        assert_eq!(registry.next_id, u64::MAX);
    }

    #[test]
    fn registered_device_can_be_accessed_mutably() {
        let mut registry = DeviceRegistry::new();

        let id = registry.register(create_test_device()).unwrap();

        let device = registry.get_mut(id);

        assert!(device.is_some());
    }

    #[test]
    fn registered_device_can_be_prepared_and_processed() {
        let mut registry = DeviceRegistry::new();

        let id = registry.register(create_test_device()).unwrap();

        let device = registry.get_mut(id).unwrap();

        let spec = crate::devices::ProcessSpec {
            sample_rate: 48_000.0,
            channels: 2,
            max_block_size: 128,
        };

        device.prepare(spec).unwrap();

        let context = crate::devices::ProcessContext::from_spec(&spec);
        let mut buffer = [0.0_f32; 4];

        device.process(&mut buffer, &context);

        assert!(buffer.iter().any(|sample| *sample != 0.0));

        device.reset();
    }
}
