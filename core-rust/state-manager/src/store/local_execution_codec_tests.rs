use super::*;
use crate::engine_prelude::system::system_modules::costing::RoyaltyRecipient;
use radix_engine_interface::types::BootLoaderField;

/// What a mainnet node stored, on v1.2.0.3 or v1.2.0.4, for three protocol updates: Anemone's and two of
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

        let VersionedExecution::<TransactionCostingParametersReceiptV1>::V1(old) =
            scrypto_decode(stored).unwrap();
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

fn node(entity: EntityType, last: u8) -> NodeId {
    let mut bytes = [last; NodeId::LENGTH];
    bytes[0] = entity as u8;
    NodeId(bytes)
}

fn package() -> PackageAddress {
    PackageAddress::try_from(node(EntityType::GlobalPackage, 1).0).unwrap()
}

fn component() -> ComponentAddress {
    ComponentAddress::try_from(node(EntityType::GlobalGenericComponent, 2).0).unwrap()
}

fn vault() -> NodeId {
    node(EntityType::InternalFungibleVault, 3)
}

fn type_id<T: AsRef<NodeId>>(owner: T, index: usize) -> FullyScopedTypeId<T> {
    FullyScopedTypeId(
        owner,
        SchemaHash(hash([index as u8])),
        LocalTypeId::SchemaLocalIndex(index),
    )
}

fn type_reference(index: usize) -> ObjectSubstateTypeReference {
    ObjectSubstateTypeReference::Package(PackageTypeReference {
        full_type_id: type_id(package(), index),
    })
}

/// Every kind of substate that an old row can hold, and what each is called now.
fn structures() -> Vec<(Structure, SubstateSystemStructure)> {
    use SubstateSystemStructure as Now;
    let system_field = |old, new| {
        (
            Structure::SystemField(SystemField { field_kind: old }),
            Now::SystemField(SystemFieldStructure { field_kind: new }),
        )
    };
    let store_entry = KeyValueStoreEntryStructure {
        key_full_type_id: type_id(vault(), 1),
        value_full_type_id: type_id(vault(), 2),
    };
    let field = FieldStructure {
        value_schema: type_reference(3),
    };
    let key_value = KeyValuePartitionEntryStructure {
        key_schema: type_reference(4),
        value_schema: type_reference(5),
    };
    let index = IndexPartitionEntryStructure {
        key_schema: type_reference(6),
        value_schema: type_reference(7),
    };
    let sorted_index = SortedIndexPartitionEntryStructure {
        key_schema: type_reference(8),
        value_schema: type_reference(9),
    };
    vec![
        system_field(FieldKind::TypeInfo, SystemFieldKind::TypeInfo),
        system_field(
            FieldKind::BootLoader(BootLoaderKind::Kernel),
            SystemFieldKind::KernelBoot,
        ),
        system_field(
            FieldKind::BootLoader(BootLoaderKind::System),
            SystemFieldKind::SystemBoot,
        ),
        system_field(
            FieldKind::BootLoader(BootLoaderKind::Vm),
            SystemFieldKind::VmBoot,
        ),
        (Structure::SystemSchema, Now::SystemSchema),
        (
            Structure::KeyValueStoreEntry(store_entry.clone()),
            Now::KeyValueStoreEntry(store_entry),
        ),
        (
            Structure::ObjectField(field.clone()),
            Now::ObjectField(field),
        ),
        (
            Structure::ObjectKeyValuePartitionEntry(key_value.clone()),
            Now::ObjectKeyValuePartitionEntry(key_value),
        ),
        (
            Structure::ObjectIndexPartitionEntry(index.clone()),
            Now::ObjectIndexPartitionEntry(index),
        ),
        (
            Structure::ObjectSortedIndexPartitionEntry(sorted_index.clone()),
            Now::ObjectSortedIndexPartitionEntry(sorted_index),
        ),
    ]
}

/// A row with something in every field, and no value twice.
fn full_row() -> LocalTransactionExecutionV1 {
    let mut substates_system_structure = BySubstate::new();
    for (key, (_, structure)) in structures().into_iter().enumerate() {
        let key = SubstateKey::Field(key as u8);
        substates_system_structure.add(&vault(), &PartitionNumber(7), &key, structure);
    }
    let change = |amount: u32| indexmap!(XRD => BalanceChange::Fungible(amount.into()));
    LocalTransactionExecutionV1 {
        outcome: DetailedTransactionOutcomeV1::Success(vec![vec![1, 2], vec![3]]),
        fee_summary: TransactionFeeSummary {
            total_execution_cost_units_consumed: 10,
            total_finalization_cost_units_consumed: 11,
            total_execution_cost_in_xrd: 12.into(),
            total_finalization_cost_in_xrd: 13.into(),
            total_tipping_cost_in_xrd: 14.into(),
            total_storage_cost_in_xrd: 15.into(),
            total_royalty_cost_in_xrd: 16.into(),
        },
        fee_source: FeeSource {
            paying_vaults: indexmap!(vault() => 17.into()),
        },
        fee_destination: FeeDestination {
            to_proposer: 18.into(),
            to_validator_set: 19.into(),
            to_burn: 20.into(),
            to_royalty_recipients: indexmap!(
                RoyaltyRecipient::Package(package(), vault()) => 21.into()
            ),
        },
        engine_costing_parameters: CostingParameters {
            execution_cost_unit_limit: 22,
            ..CostingParameters::babylon_genesis()
        },
        transaction_costing_parameters: TransactionCostingParametersReceiptV1 {
            tip_percentage: 23,
            free_credit_in_xrd: 24.into(),
        },
        application_logs: vec![(crate::engine_prelude::Level::Warn, "a log".to_string())],
        state_update_summary: StateUpdateSummary {
            new_packages: indexset!(package()),
            new_components: indexset!(component()),
            new_resources: indexset!(XRD),
            new_vaults: indexset!(InternalAddress::try_from(vault().0).unwrap()),
            vault_balance_changes: indexmap!(
                vault() => (XRD, BalanceChange::Fungible(25.into()))
            ),
        },
        global_balance_summary: GlobalBalanceSummary {
            global_balance_changes: indexmap!(component().into() => change(26)),
            resultant_fungible_account_balances: indexmap!(
                component().into() => indexmap!(XRD => 32.into())
            ),
        },
        substates_system_structure,
        events_system_structure: indexmap!(
            EventTypeIdentifier(Emitter::Method(vault(), ModuleId::Main), "Event".to_string())
                => EventSystemStructure {
                    package_type_reference: PackageTypeReference {
                        full_type_id: type_id(package(), 27),
                    },
                }
        ),
        next_epoch: Some(EpochChangeEvent {
            epoch: Epoch::of(28),
            validator_set: ActiveValidatorSet {
                validators_by_stake_desc: indexmap!(component() => Validator {
                    key: Secp256k1PublicKey([29; Secp256k1PublicKey::LENGTH]),
                    stake: 30.into(),
                }),
            },
            significant_protocol_update_readiness: indexmap!("update".to_string() => 31.into()),
        }),
    }
}

/// [`full_row`] as v1.2.0.3 and v1.2.0.4 had it.
fn full_old_row() -> Execution<TransactionCostingParametersReceiptV1> {
    let row = full_row();
    let mut substates_system_structure = BySubstate::new();
    for (key, (structure, _)) in structures().into_iter().enumerate() {
        let key = SubstateKey::Field(key as u8);
        substates_system_structure.add(&vault(), &PartitionNumber(7), &key, structure);
    }
    Execution {
        outcome: row.outcome,
        fee_summary: row.fee_summary,
        fee_source: row.fee_source,
        fee_destination: row.fee_destination,
        engine_costing_parameters: row.engine_costing_parameters,
        transaction_costing_parameters: row.transaction_costing_parameters,
        application_logs: row.application_logs,
        state_update_summary: row.state_update_summary,
        global_balance_summary: row.global_balance_summary,
        substates_system_structure,
        events_system_structure: row.events_system_structure,
        next_epoch: row.next_epoch,
    }
}

/// The bytes that v1.2.0.3 and v1.2.0.4 stored for `row`.
fn stored_with_two(row: Execution<TransactionCostingParametersReceiptV1>) -> Vec<u8> {
    scrypto_encode(&VersionedExecution::V1(row)).unwrap()
}

/// The bytes that v1.2.0.1 and v1.2.0.2 stored for `row`.
fn stored_with_three(row: Execution<TransactionCostingParametersReceiptV1>) -> Vec<u8> {
    let two = row.transaction_costing_parameters;
    scrypto_encode(&VersionedExecution::V1(Execution {
        outcome: row.outcome,
        fee_summary: row.fee_summary,
        fee_source: row.fee_source,
        fee_destination: row.fee_destination,
        engine_costing_parameters: row.engine_costing_parameters,
        transaction_costing_parameters: ThreeCostingParameters {
            tip_percentage: two.tip_percentage,
            free_credit_in_xrd: two.free_credit_in_xrd,
            abort_when_loan_repaid: false,
        },
        application_logs: row.application_logs,
        state_update_summary: row.state_update_summary,
        global_balance_summary: row.global_balance_summary,
        substates_system_structure: row.substates_system_structure,
        events_system_structure: row.events_system_structure,
        next_epoch: row.next_epoch,
    }))
    .unwrap()
}

#[test]
fn no_field_of_an_old_row_is_lost_or_changed() {
    let codec = LocalTransactionExecutionDbCodec::default();
    let expected = codec.encode(&full_row().into());
    for (releases, stored) in [
        ("v1.2.0.1 and v1.2.0.2", stored_with_three(full_old_row())),
        ("v1.2.0.3 and v1.2.0.4", stored_with_two(full_old_row())),
    ] {
        assert!(
            scrypto_decode::<VersionedLocalTransactionExecution>(&stored).is_err(),
            "{releases}"
        );
        assert_eq!(codec.encode(&codec.decode(&stored)), expected, "{releases}");
    }
}

/// v1.2.0.1 and v1.2.0.2 wrote the third parameter in every row, not only in protocol updates.
#[test]
fn a_real_row_with_the_third_costing_parameter_reads_the_same() {
    let codec = LocalTransactionExecutionDbCodec::default();
    for (version, stored) in MAINNET {
        let VersionedExecution::<TransactionCostingParametersReceiptV1>::V1(row) =
            scrypto_decode(stored).unwrap();
        let with_three = stored_with_three(row);
        assert_ne!(with_three, stored, "{version}");
        assert_eq!(
            codec.encode(&codec.decode(&with_three)),
            codec.encode(&codec.decode(stored)),
            "{version}"
        );
    }
}

/// What the node says of a row without its last byte.
fn complaint_about_a_cut_row(row: &[u8]) -> String {
    let cut = row[..row.len() - 1].to_vec();
    let panic = std::panic::catch_unwind(move || {
        LocalTransactionExecutionDbCodec::default().decode(&cut);
    })
    .expect_err("a damaged row was read");
    *panic.downcast::<String>().unwrap()
}

#[test]
fn a_damaged_row_is_refused_with_the_reason_of_each_format() {
    let current = LocalTransactionExecutionDbCodec::default().encode(&full_row().into());
    for row in [MAINNET[0].1, &stored_with_three(full_old_row()), &current] {
        let complaint = complaint_about_a_cut_row(row);
        for expected in [
            "local execution row that no known format can read",
            "Current format: ",
            "Format of v1.2.0.3 and v1.2.0.4: ",
            "Format of v1.2.0.1 and v1.2.0.2: ",
            // The damage itself, in whichever format is that of the row.
            "BufferUnderflow",
        ] {
            assert!(complaint.contains(expected), "{expected}: {complaint}");
        }
    }
}
