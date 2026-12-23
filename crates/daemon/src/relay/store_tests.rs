use super::*;
use terminator_relay_proto::LocalSigner;

fn paired(data: &Path) -> (Store, String) {
    let mut store = Store::load(data);
    let key = LocalSigner::generate().public_key_bytes();
    let entry = DeviceEntry::new(&key, "Work iPhone").unwrap();
    let id = store.add(entry, 5, &[7; 32]).unwrap();
    (store, id)
}

fn restore(file: &Path, backup: &[u8]) {
    std::fs::remove_file(file).unwrap();
    terminator_core::secret_file::write_secret(file, backup).unwrap();
}

#[test]
fn a_restored_device_file_never_reuses_a_push_seq() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(DEVICES_FILE);
    let (mut store, id) = paired(dir.path());
    assert_eq!(store.next_seq_at(&id, 1_000).unwrap(), 1_000);
    let backup = std::fs::read(&file).unwrap();
    // Later pushes grow by one, whatever the clock says.
    assert_eq!(store.next_seq_at(&id, 9_000).unwrap(), 1_001);
    assert_eq!(store.next_seq_at(&id, 10).unwrap(), 1_002);
    // Restored under the running daemon.
    restore(&file, &backup);
    assert_eq!(store.next_seq_at(&id, 20_000).unwrap(), 20_000);
    // Restored while the daemon was stopped.
    restore(&file, &backup);
    let mut store = Store::load(dir.path());
    assert_eq!(store.next_seq_at(&id, 30_000).unwrap(), 30_000);
    // Without a restore, a clock that went back still gives a higher number.
    let mut store = Store::load(dir.path());
    assert_eq!(store.next_seq_at(&id, 5).unwrap(), 30_001);
}

#[test]
fn a_new_pairing_of_the_same_phone_starts_above_its_old_push_seq() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, id) = paired(dir.path());
    assert_eq!(store.next_seq_at(&id, 1_000).unwrap(), 1_000);
    let entry = store.list().devices.remove(0);
    store.add(entry, 6, &[8; 32]).unwrap();
    assert_eq!(store.next_seq_at(&id, 2_000).unwrap(), 2_000);
}

#[test]
fn a_copied_data_folder_uses_other_push_seqs() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let (mut original, id) = paired(first.path());
    original.next_seq_at(&id, 1_000).unwrap();
    let bytes = std::fs::read(first.path().join(DEVICES_FILE)).unwrap();
    let file = second.path().join(DEVICES_FILE);
    terminator_core::secret_file::write_secret(&file, &bytes).unwrap();
    let mut copy = Store::load(second.path());
    assert_eq!(original.next_seq_at(&id, 2_000).unwrap(), 1_001);
    assert_eq!(copy.next_seq_at(&id, 2_000).unwrap(), 2_000);
    assert_eq!(original.next_seq_at(&id, 2_001).unwrap(), 1_002);
    assert_eq!(copy.next_seq_at(&id, 2_001).unwrap(), 2_001);
}

#[test]
fn the_relay_list_has_no_device_names() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = paired(dir.path());
    let list = store.list();
    list.validate().unwrap();
    assert_eq!(list.devices.len(), 1);
    assert!(!serde_json::to_string(&list).unwrap().contains("iPhone"));
    assert_eq!(store.find(&id).unwrap().name, "Work iPhone");
}
