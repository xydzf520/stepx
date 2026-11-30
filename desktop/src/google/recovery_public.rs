//! Public distribution keeps Google Play inspection user initiated.
use crate::{adb::Adb, device::Device};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecoveryPhase {
    #[default]
    Idle,
    Checking,
    Waiting,
    Repairing,
    Healthy,
    Retrying,
    NeedsAttention,
    Cancelled,
    Blocked,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoverySnapshot {
    pub phase: RecoveryPhase,
    pub message: String,
    pub retry_after_seconds: u64,
    pub in_flight: bool,
}


#[derive(Clone, Default)]
pub struct RecoveryCoordinator;
impl RecoveryCoordinator {
    pub fn tick(&self, _device: &Device, _adb: &Adb, _enabled: bool, _busy: bool) -> RecoverySnapshot { RecoverySnapshot::default() }
    pub fn snapshot(&self, _serial: &str) -> RecoverySnapshot { RecoverySnapshot::default() }
    pub fn force_request_now(&self, _serial: &str) {}
    pub fn request_now(&self, _serial: &str) {}
    pub fn retry_now(&self, _serial: &str) {}
    pub fn cancel(&self) {}
    pub fn disconnect(&self) {}
}
