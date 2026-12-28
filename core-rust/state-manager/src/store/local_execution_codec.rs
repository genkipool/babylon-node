/* Copyright 2021 Radix Publishing Ltd incorporated in Jersey (Channel Islands).
 *
 * Licensed under the Radix License, Version 1.0 (the "License"); you may not use this
 * file except in compliance with the License. You may obtain a copy of the License at:
 *
 * radixfoundation.org/licenses/LICENSE-v1
 *
 * The Licensor hereby grants permission for the Canonical version of the Work to be
 * published, distributed and used under or by reference to the Licensor’s trademark
 * Radix ® and use of any unregistered trade names, logos or get-up.
 *
 * The Licensor provides the Work (and each Contributor provides its Contributions) on an
 * "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied,
 * including, without limitation, any warranties or conditions of TITLE, NON-INFRINGEMENT,
 * MERCHANTABILITY, or FITNESS FOR A PARTICULAR PURPOSE.
 *
 * Whilst the Work is capable of being deployed, used and adopted (instantiated) to create
 * a distributed ledger it is your responsibility to test and validate the code, together
 * with all logic and performance of that code under all foreseeable scenarios.
 *
 * The Licensor does not make or purport to make and hereby excludes liability for all
 * and any representation, warranty or undertaking in any form whatsoever, whether express
 * or implied, to any entity or person, including any representation, warranty or
 * undertaking, as to the functionality security use, value or other characteristics of
 * any distributed ledger nor in respect the functioning or value of any tokens which may
 * be created stored or transferred using the Work. The Licensor does not warrant that the
 * Work or any use of the Work complies with any law or regulation in any territory where
 * it may be implemented or used or that it will be appropriate for any specific purpose.
 *
 * Neither the licensor nor any current or former employees, officers, directors, partners,
 * trustees, representatives, agents, advisors, contractors, or volunteers of the Licensor
 * shall be liable for any direct or indirect, special, incidental, consequential or other
 * losses of any kind, in tort, contract or otherwise (including but not limited to loss
 * of revenue, income or profits, or loss of use or data, or loss of reputation, or loss
 * of any economic or other opportunity of whatsoever nature or howsoever arising), arising
 * out of or in connection with (without limitation of any use, misuse, of any ledger system
 * or use made or its functionality or any performance or operation of any code or protocol
 * caused by bugs or programming or logic errors or otherwise);
 *
 * A. any offer, purchase, holding, use, sale, exchange or transmission of any
 * cryptographic keys, tokens or assets created, exchanged, stored or arising from any
 * interaction with the Work;
 *
 * B. any failure in a transmission or loss of any token or assets keys or other digital
 * artefacts due to errors in transmission;
 *
 * C. bugs, hacks, logic errors or faults in the Work or any communication;
 *
 * D. system software or apparatus including but not limited to losses caused by errors
 * in holding or transmitting tokens by any third-party;
 *
 * E. breaches or failure of security including hacker attacks, loss or disclosure of
 * password, loss of private key, unauthorised use or misuse of such passwords or keys;
 *
 * F. any losses including loss of anticipated savings or other benefits resulting from
 * use of the Work or any changes to the Work (however implemented).
 *
 * You are solely responsible for; testing, validating and evaluation of all operation
 * logic, functionality, security and appropriateness of using the Work for any commercial
 * or non-commercial purpose and for any reproduction or redistribution by You of the
 * Work. You assume all risks associated with Your use of the Work and the exercise of
 * permissions under this License.
 */

//! Reads the local executions that nodes v1.2.0.x wrote.
//!
//! Those releases stored the substates of the boot loader as `BootLoader(kind)`. From v1.2.1 on
//! the engine names each kind directly, under the same version of the stored type, so the current
//! type cannot decode what they wrote. Such rows are those of the transactions that change the boot
//! loader: the protocol updates committed while one of those releases was running.

use crate::prelude::*;

/// The codec of [`LocalTransactionExecution`]: writes the current type, reads that of v1.2.0.x too.
#[derive(Default)]
pub struct LocalTransactionExecutionDbCodec {
    current: VersionedDbCodec<
        SborDbCodec<VersionedLocalTransactionExecution>,
        LocalTransactionExecution,
        VersionedLocalTransactionExecution,
    >,
}

impl DbCodec<LocalTransactionExecution> for LocalTransactionExecutionDbCodec {
    fn encode(&self, value: &LocalTransactionExecution) -> Vec<u8> {
        self.current.encode(value)
    }

    fn decode(&self, bytes: &[u8]) -> LocalTransactionExecution {
        if let Ok(current) = scrypto_decode::<VersionedLocalTransactionExecution>(bytes) {
            return current.fully_update_and_into_latest_version();
        }
        match scrypto_decode::<VersionedExecution>(bytes) {
            Ok(VersionedExecution::V1(old)) => LocalTransactionExecutionV1::from(old).into(),
            // Neither: the current type explains what is wrong.
            Err(_) => self.current.decode(bytes),
        }
    }
}

/// `VersionedLocalTransactionExecution` as v1.2.0.x had it.
#[derive(ScryptoSbor)]
enum VersionedExecution {
    V1(Execution),
}

/// `LocalTransactionExecutionV1` as v1.2.0.x had it.
#[derive(ScryptoSbor)]
struct Execution {
    outcome: DetailedTransactionOutcomeV1,
    fee_summary: TransactionFeeSummary,
    fee_source: FeeSource,
    fee_destination: FeeDestination,
    engine_costing_parameters: CostingParameters,
    transaction_costing_parameters: TransactionCostingParametersReceiptV1,
    application_logs: Vec<(crate::engine_prelude::Level, String)>,
    state_update_summary: StateUpdateSummary,
    global_balance_summary: GlobalBalanceSummary,
    substates_system_structure: BySubstate<Structure>,
    events_system_structure: IndexMap<EventTypeIdentifier, EventSystemStructure>,
    next_epoch: Option<EpochChangeEvent>,
}

/// `SubstateSystemStructure` as v1.2.0.x had it.
#[derive(ScryptoSbor)]
enum Structure {
    SystemField(SystemField),
    SystemSchema,
    KeyValueStoreEntry(KeyValueStoreEntryStructure),
    ObjectField(FieldStructure),
    ObjectKeyValuePartitionEntry(KeyValuePartitionEntryStructure),
    ObjectIndexPartitionEntry(IndexPartitionEntryStructure),
    ObjectSortedIndexPartitionEntry(SortedIndexPartitionEntryStructure),
}

#[derive(ScryptoSbor)]
struct SystemField {
    field_kind: FieldKind,
}

#[derive(ScryptoSbor)]
enum FieldKind {
    TypeInfo,
    BootLoader(BootLoaderKind),
}

#[derive(ScryptoSbor)]
enum BootLoaderKind {
    KernelBoot,
    SystemBoot,
    VmBoot,
}

impl From<Execution> for LocalTransactionExecutionV1 {
    fn from(old: Execution) -> Self {
        let mut substates_system_structure = BySubstate::new();
        for (SubstateReference(node, partition, key), structure) in
            old.substates_system_structure.iter()
        {
            substates_system_structure.add(&node, &partition, &key, structure.into());
        }
        Self {
            outcome: old.outcome,
            fee_summary: old.fee_summary,
            fee_source: old.fee_source,
            fee_destination: old.fee_destination,
            engine_costing_parameters: old.engine_costing_parameters,
            transaction_costing_parameters: old.transaction_costing_parameters,
            application_logs: old.application_logs,
            state_update_summary: old.state_update_summary,
            global_balance_summary: old.global_balance_summary,
            substates_system_structure,
            events_system_structure: old.events_system_structure,
            next_epoch: old.next_epoch,
        }
    }
}

impl From<&Structure> for SubstateSystemStructure {
    fn from(old: &Structure) -> Self {
        match old {
            Structure::SystemField(SystemField { field_kind }) => {
                let field_kind = match field_kind {
                    FieldKind::TypeInfo => SystemFieldKind::TypeInfo,
                    FieldKind::BootLoader(BootLoaderKind::KernelBoot) => {
                        SystemFieldKind::KernelBoot
                    }
                    FieldKind::BootLoader(BootLoaderKind::SystemBoot) => {
                        SystemFieldKind::SystemBoot
                    }
                    FieldKind::BootLoader(BootLoaderKind::VmBoot) => SystemFieldKind::VmBoot,
                };
                Self::SystemField(SystemFieldStructure { field_kind })
            }
            Structure::SystemSchema => Self::SystemSchema,
            Structure::KeyValueStoreEntry(s) => Self::KeyValueStoreEntry(s.clone()),
            Structure::ObjectField(s) => Self::ObjectField(s.clone()),
            Structure::ObjectKeyValuePartitionEntry(s) => {
                Self::ObjectKeyValuePartitionEntry(s.clone())
            }
            Structure::ObjectIndexPartitionEntry(s) => Self::ObjectIndexPartitionEntry(s.clone()),
            Structure::ObjectSortedIndexPartitionEntry(s) => {
                Self::ObjectSortedIndexPartitionEntry(s.clone())
            }
        }
    }
}

#[cfg(test)]
#[path = "local_execution_codec_tests.rs"]
mod tests;
