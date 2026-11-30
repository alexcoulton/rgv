//! The receipts a connection has issued (ADR 0010, "Receipts and reconnection").
//!
//! Receipts stay on the server; the client holds tokens. The store is bounded: when it is full
//! the oldest receipts go first, and a token the store no longer has is reported to the client
//! as unknown, so that chunk is simply decoded again.

use std::collections::{HashMap, VecDeque};

use rgv_hts::{PositionedChunkReceipt, ServedReceiptFacts};

/// Most bytes of receipts kept per connection.
const MAXIMUM_RECEIPT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct ReceiptStore {
    receipts: HashMap<u64, PositionedChunkReceipt>,
    order: VecDeque<u64>,
    bytes: usize,
    next_id: u64,
}

impl ReceiptStore {
    /// Keeps `receipt` and returns the token id and facts the client gets for it.
    pub(crate) fn insert(&mut self, receipt: PositionedChunkReceipt) -> (u64, ServedReceiptFacts) {
        self.next_id += 1;
        let id = self.next_id;
        let facts = receipt.served_facts();
        self.bytes = self.bytes.saturating_add(receipt.estimated_bytes());
        self.receipts.insert(id, receipt);
        self.order.push_back(id);
        while self.bytes > MAXIMUM_RECEIPT_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(evicted) = self.receipts.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(evicted.estimated_bytes());
            }
        }
        (id, facts)
    }

    /// The receipts for `tokens`, and the tokens no longer held.
    pub(crate) fn resolve(&self, tokens: &[u64]) -> (Vec<PositionedChunkReceipt>, Vec<u64>) {
        let mut receipts = Vec::with_capacity(tokens.len());
        let mut unknown = Vec::new();
        for token in tokens {
            match self.receipts.get(token) {
                Some(receipt) => receipts.push(receipt.clone()),
                None => unknown.push(*token),
            }
        }
        (receipts, unknown)
    }
}
