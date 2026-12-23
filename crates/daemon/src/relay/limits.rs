//! Per-device and per-operation budgets for notice operations, shared by the
//! relay engine and the loopback phone page. A Notices-only device must not
//! exhaust the daemon or the relay's outbound frame budget.
use std::collections::{HashMap, VecDeque};
use terminator_relay_proto::app::PhoneOp;

/// Relay accounting window.
pub const WINDOW_MS: u64 = 10_000;
/// Largest notice response, encoded JSON bytes.
pub const MAX_RESPONSE_BYTES: usize = 128 * 1024;
/// Worst-case response bytes reserved while one operation runs.
pub const MAX_SCREEN_BYTES: usize = 48 * 1024;

/// One rate-limited notice operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NoticeOp {
    List,
    Ping,
    Peek,
    Reply,
    Allow,
    Deny,
    Dismiss,
    Snooze,
    PermissionDetails,
}

impl NoticeOp {
    pub(crate) fn of(op: &PhoneOp) -> Option<Self> {
        match op {
            PhoneOp::List => Some(Self::List),
            PhoneOp::Ping => Some(Self::Ping),
            PhoneOp::Peek { .. } => Some(Self::Peek),
            PhoneOp::Reply { .. } => Some(Self::Reply),
            PhoneOp::Allow { .. } => Some(Self::Allow),
            PhoneOp::Deny { .. } => Some(Self::Deny),
            PhoneOp::Dismiss { .. } => Some(Self::Dismiss),
            PhoneOp::Snooze { .. } => Some(Self::Snooze),
            PhoneOp::PermissionDetails { .. } => Some(Self::PermissionDetails),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Ping => "ping",
            Self::Peek => "peek",
            Self::Reply => "reply",
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Dismiss => "dismiss",
            Self::Snooze => "snooze",
            Self::PermissionDetails => "permission_details",
        }
    }

    /// `(max requests per 10 s, max request+response bytes per 10 s)`.
    fn limits(self) -> (usize, usize) {
        match self {
            Self::List => (12, 512 * 1024),
            Self::Ping => (40, 16 * 1024),
            Self::Peek => (10, 512 * 1024),
            Self::Reply => (20, 128 * 1024),
            Self::Allow | Self::Deny => (6, 64 * 1024),
            Self::Dismiss | Self::Snooze => (30, 64 * 1024),
            Self::PermissionDetails => (12, 512 * 1024),
        }
    }

    /// Largest response this operation may produce (encoded JSON bytes).
    pub(crate) fn max_response(self) -> usize {
        match self {
            Self::Peek => MAX_SCREEN_BYTES.saturating_add(1024),
            Self::List => MAX_RESPONSE_BYTES,
            // JSON escapes at most double 8 KiB of showable text.
            Self::PermissionDetails => 24 * 1024,
            _ => 2048,
        }
    }
}

/// Other operations that the relay worker runs itself: only their number is
/// limited. The limits are far above what the iPhone app sends (`hosts_info`
/// every 20 s and after events, `swarm_list` every 4 s at most, `apns` once
/// per connection, one `review_cancel` per closed review page).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WorkerOp {
    Apns,
    HostsInfo,
    SwarmList,
    ReviewCancel,
}

impl WorkerOp {
    pub(crate) fn of(op: &PhoneOp) -> Option<Self> {
        match op {
            PhoneOp::Apns { .. } => Some(Self::Apns),
            PhoneOp::HostsInfo => Some(Self::HostsInfo),
            PhoneOp::SwarmList => Some(Self::SwarmList),
            PhoneOp::ReviewCancel { .. } => Some(Self::ReviewCancel),
            _ => None,
        }
    }

    /// Max requests per device per 10 s.
    fn limit(self) -> usize {
        match self {
            Self::Apns => 6,
            Self::HostsInfo => 30,
            Self::SwarmList => 15,
            Self::ReviewCancel => 60,
        }
    }
}

const DEVICE_REQUESTS: usize = 60;
const DEVICE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct Budget {
    hits: VecDeque<u64>,
    bytes: VecDeque<(u64, usize)>,
    refunds: VecDeque<(u64, usize)>,
}

impl Budget {
    fn prune(&mut self, now: u64) {
        let old = |at: u64| now.saturating_sub(at) >= WINDOW_MS;
        while self.hits.front().is_some_and(|at| old(*at)) {
            self.hits.pop_front();
        }
        while self.bytes.front().is_some_and(|(at, _)| old(*at)) {
            self.bytes.pop_front();
        }
        while self.refunds.front().is_some_and(|(at, _)| old(*at)) {
            self.refunds.pop_front();
        }
    }

    fn used_bytes(&self) -> usize {
        let added: usize = self.bytes.iter().map(|(_, n)| *n).sum();
        let refunded: usize = self.refunds.iter().map(|(_, n)| *n).sum();
        added.saturating_sub(refunded)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "budget window helper with explicit window limits"
    )]
    fn charge(&mut self, now: u64, bytes: usize, max_hits: usize, max_bytes: usize) -> bool {
        self.prune(now);
        if self.hits.len() >= max_hits {
            return false;
        }
        if self.used_bytes().saturating_add(bytes) > max_bytes {
            return false;
        }
        self.hits.push_back(now);
        self.bytes.push_back((now, bytes));
        true
    }

    fn refund(&mut self, now: u64, bytes: usize) {
        if bytes == 0 {
            return;
        }
        self.prune(now);
        self.refunds.push_back((now, bytes));
    }

    fn rollback_last(&mut self) {
        self.hits.pop_back();
        self.bytes.pop_back();
    }
}

#[derive(Default)]
struct DeviceBudget {
    total: Budget,
    ops: HashMap<NoticeOp, Budget>,
}

/// One reserved operation. Finish it with the exact response byte count so
/// unused reservation returns to the budget.
pub(crate) struct NoticeLease {
    device: String,
    op: NoticeOp,
    now: u64,
    request_bytes: usize,
    reserved_response: usize,
}

/// All notice-operation budgets of one daemon generation.
#[derive(Default)]
pub(crate) struct NoticeLimits {
    devices: HashMap<String, DeviceBudget>,
    worker: HashMap<(String, WorkerOp), VecDeque<u64>>,
}

impl NoticeLimits {
    /// Counts one worker operation; `false` when the device is over its limit.
    pub(crate) fn allow_worker(&mut self, device: &str, op: WorkerOp, now: u64) -> bool {
        self.worker.retain(|_, hits| {
            hits.retain(|at| now.saturating_sub(*at) < WINDOW_MS);
            !hits.is_empty()
        });
        let hits = self.worker.entry((device.to_owned(), op)).or_default();
        if hits.len() >= op.limit() {
            return false;
        }
        hits.push_back(now);
        true
    }

    fn prune_devices(&mut self, now: u64) {
        self.devices.retain(|_, device| {
            device.total.prune(now);
            let keep = !device.total.hits.is_empty()
                || device.total.used_bytes() > 0
                || !device.total.refunds.is_empty();
            for budget in device.ops.values_mut() {
                budget.prune(now);
            }
            keep
        });
    }

    /// Reserves one operation and its worst-case response bytes.
    #[expect(
        clippy::too_many_arguments,
        reason = "a lease needs the device, operation, time and request size"
    )]
    pub(crate) fn reserve(
        &mut self,
        device: &str,
        op: NoticeOp,
        now: u64,
        request_bytes: usize,
    ) -> Option<NoticeLease> {
        let (max_hits, max_bytes) = op.limits();
        let response = op.max_response();
        let reserved = request_bytes.saturating_add(response);
        let device_budget = self.devices.entry(device.to_owned()).or_default();
        let mut total = std::mem::take(&mut device_budget.total);
        let total_ok = total.charge(now, reserved, DEVICE_REQUESTS, DEVICE_BYTES);
        device_budget.total = total;
        if !total_ok {
            self.prune_devices(now);
            return None;
        }
        let budget = device_budget.ops.entry(op).or_default();
        if !budget.charge(now, reserved, max_hits, max_bytes) {
            // Roll back the total charge completely.
            let mut total = std::mem::take(&mut device_budget.total);
            total.rollback_last();
            device_budget.total = total;
            self.prune_devices(now);
            return None;
        }
        Some(NoticeLease {
            device: device.to_owned(),
            op,
            now,
            request_bytes,
            reserved_response: response,
        })
    }

    /// Records the actual response size and returns unused reservation.
    pub(crate) fn finish(&mut self, lease: NoticeLease, response_bytes: usize) {
        let reserved = lease.request_bytes.saturating_add(lease.reserved_response);
        let actual = lease
            .request_bytes
            .saturating_add(response_bytes)
            .min(reserved);
        let refund = reserved.saturating_sub(actual);
        if let Some(device) = self.devices.get_mut(&lease.device) {
            device.total.refund(lease.now, refund);
            if let Some(op) = device.ops.get_mut(&lease.op) {
                op.refund(lease.now, refund);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notices_device_has_per_op_and_total_budgets() {
        let mut limits = NoticeLimits::default();
        let now = 1_000;
        for _ in 0..12 {
            let lease = limits.reserve("d", NoticeOp::List, now, 20).unwrap();
            limits.finish(lease, 100);
        }
        assert!(limits.reserve("d", NoticeOp::List, now, 20).is_none());
        assert!(limits.reserve("d", NoticeOp::Reply, now, 20).is_some());
        // Another device has its own budget.
        let lease = limits.reserve("other", NoticeOp::List, now, 20).unwrap();
        limits.finish(lease, 100);
        // The window slides.
        let lease = limits
            .reserve("d", NoticeOp::List, now + WINDOW_MS, 20)
            .unwrap();
        limits.finish(lease, 100);
    }

    #[test]
    fn worker_operations_have_a_limit_per_device_and_operation() {
        let mut limits = NoticeLimits::default();
        for op in [
            WorkerOp::Apns,
            WorkerOp::HostsInfo,
            WorkerOp::SwarmList,
            WorkerOp::ReviewCancel,
        ] {
            for _ in 0..op.limit() {
                assert!(limits.allow_worker("d", op, 1_000));
            }
            assert!(!limits.allow_worker("d", op, 1_000), "{op:?}");
            assert!(limits.allow_worker("other", op, 1_000));
            assert!(limits.allow_worker("d", op, 1_000 + WINDOW_MS));
        }
    }

    #[test]
    fn large_responses_are_charged_against_the_byte_budget() {
        let mut limits = NoticeLimits::default();
        let now = 5;
        for _ in 0..10 {
            let lease = limits.reserve("d", NoticeOp::Peek, now, 20).unwrap();
            limits.finish(lease, MAX_SCREEN_BYTES);
        }
        assert!(limits.reserve("d", NoticeOp::Peek, now, 20).is_none());
        assert!(limits.reserve("other", NoticeOp::Peek, now, 20).is_some());
    }
}
