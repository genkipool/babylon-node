use super::*;
use radix_engine_interface::types::BootLoaderField;

/// What a mainnet node on v1.2.0.x stored for three protocol updates: Anemone's and two of
/// Bottlenose's.
const MAINNET: [(u64, &[u8]); 3] = [
    (
        45_746_678,
        include_bytes!("testdata/mainnet_v1_2_0_execution_45746678.bin"),
    ),
    (
        92_004_927,
        include_bytes!("testdata/mainnet_v1_2_0_execution_92004927.bin"),
    ),
    (
        92_004_930,
        include_bytes!("testdata/mainnet_v1_2_0_execution_92004930.bin"),
    ),
];

fn boot_loader_kinds(execution: &LocalTransactionExecution) -> Vec<(u8, SystemFieldKind)> {
    execution
        .substates_system_structure
        .iter()
        .filter_map(
            |(SubstateReference(_, _, key), structure)| match (key, structure) {
                (
                    SubstateKey::Field(field),
                    SubstateSystemStructure::SystemField(SystemFieldStructure { field_kind }),
                ) => Some((field, *field_kind)),
                _ => None,
            },
        )
        .collect()
}

#[test]
fn rows_of_v1_2_0_are_read_and_name_the_field_they_changed() {
    let codec = LocalTransactionExecutionDbCodec::default();
    for (version, stored) in MAINNET {
        assert!(
            scrypto_decode::<VersionedLocalTransactionExecution>(stored).is_err(),
            "{version} no longer needs this codec"
        );
        let read = codec.decode(stored);
        let kinds = boot_loader_kinds(&read);
        assert!(!kinds.is_empty(), "{version}");
        // The key says which field it is, whatever the row calls it.
        for (key, kind) in kinds {
            let expected = match BootLoaderField::try_from(&SubstateKey::Field(key)) {
                Ok(BootLoaderField::KernelBoot) => SystemFieldKind::KernelBoot,
                Ok(BootLoaderField::SystemBoot) => SystemFieldKind::SystemBoot,
                Ok(BootLoaderField::VmBoot) => SystemFieldKind::VmBoot,
                _ => panic!("{version}: field {key}"),
            };
            assert_eq!(kind, expected, "{version}");
        }
    }
}

#[test]
fn what_is_read_can_be_written_again_and_nothing_else_changes() {
    let codec = LocalTransactionExecutionDbCodec::default();
    for (version, stored) in MAINNET {
        let read = codec.decode(stored);
        let written = codec.encode(&read);
        assert!(
            scrypto_decode::<VersionedLocalTransactionExecution>(&written).is_ok(),
            "{version}"
        );
        assert_eq!(codec.encode(&codec.decode(&written)), written, "{version}");

        let VersionedExecution::V1(old) = scrypto_decode(stored).unwrap();
        let same = [
            (
                scrypto_encode(&old.state_update_summary),
                scrypto_encode(&read.state_update_summary),
            ),
            (
                scrypto_encode(&old.global_balance_summary),
                scrypto_encode(&read.global_balance_summary),
            ),
            (
                scrypto_encode(&old.events_system_structure),
                scrypto_encode(&read.events_system_structure),
            ),
            (
                scrypto_encode(&old.fee_summary),
                scrypto_encode(&read.fee_summary),
            ),
        ];
        for (old, read) in same {
            assert_eq!(old.unwrap(), read.unwrap(), "{version}");
        }
        let references = |keys: Vec<SubstateReference>| scrypto_encode(&keys).unwrap();
        assert_eq!(
            references(old.substates_system_structure.iter().map(|s| s.0).collect()),
            references(
                read.substates_system_structure
                    .iter()
                    .map(|s| s.0)
                    .collect()
            ),
            "{version}"
        );
    }
}

#[test]
#[should_panic]
fn a_damaged_row_is_not_taken_for_an_old_one() {
    let stored = MAINNET[0].1;
    LocalTransactionExecutionDbCodec::default().decode(&stored[..stored.len() - 1]);
}
