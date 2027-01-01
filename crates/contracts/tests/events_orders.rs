//! The events of ordering and payments: each one alone against its schema and against its struct.
//! A row of the table is a full event. The cases are made from it: each field left out, null,
//! unknown or of another type, each amount as a decimal, each other text that the schema allows,
//! each list empty, and the field names of the other events.
//! events_core.rs holds an unknown field in the envelope. The envelope has no number.

mod common;

use common::{
    Sample, assert_events_follow_the_contract, assert_no_event,
    assert_structs_refuse_by_themselves, assert_structs_write_back_what_they_read, write_back,
};
use contracts::events::ordering::{
    OrderCancelled, OrderCollected, OrderCreated, OrderItemsSent, OrderStatusChanged,
    PaymentRefundRequested, PaymentRequested, TableCalled,
};
use contracts::events::payments::{
    GiftCardPaid, PaymentComped, PaymentFailed, PaymentMethodRemoved, PaymentMethodSaved,
    PaymentRefunded, PaymentSucceeded, ShiftClosed,
};
use serde_json::json;

#[test]
fn events_of_ordering_and_payments_follow_the_contract() {
    assert_events_follow_the_contract(&events());
}

#[test]
fn events_of_ordering_and_payments_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "events_of_ordering_and_payments_have_structs_that_refuse_by_themselves",
        &events(),
    );
}

#[test]
fn events_of_ordering_and_payments_have_structs_that_write_back_what_they_read() {
    assert_structs_write_back_what_they_read(&events());
}

#[test]
fn types_of_the_payment_provider_are_no_events_of_the_bus() {
    for name in ["refund.succeeded", "setup.succeeded"] {
        assert_no_event(name);
    }
}

fn events() -> [Sample; 16] {
    [
        Sample {
            event_type: "order.created",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "number": 12,
                "channel": "pwa",
                "total_cents": 1250,
                "pickup_at": "2026-12-21T12:30:00.000Z",
                "customer_email": "ana@example.com",
                "customer_id": "cust-1",
                "customer_name": "Ana",
                "tracking_token_hash": "0123456789abcdef".repeat(4),
                "promotion_id": "promo-1",
                "discount_cents": 100,
                "customer_phone": "+34600000000",
                "items": [{ "variant_id": "var-1", "name": "Tortilla", "qty": 2 }],
                "locale": "gl",
            }),
            write_back: write_back::<OrderCreated>,
        },
        Sample {
            event_type: "order.status_changed",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "from": "new",
                "to": "preparing",
                "actor_kind": "staff",
            }),
            write_back: write_back::<OrderStatusChanged>,
        },
        Sample {
            event_type: "order.cancelled",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "reason": "sold out",
                "cancelled_by": "staff-1",
            }),
            write_back: write_back::<OrderCancelled>,
        },
        Sample {
            event_type: "order.collected",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "customer_id": "cust-1",
                "total_cents": 1250,
                "vat_lines": [{ "vat_rate_bp": 1000, "total_cents": 1250 }],
            }),
            write_back: write_back::<OrderCollected>,
        },
        Sample {
            event_type: "order.items_sent",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "item_ids": ["item-1"],
                "station": "kitchen",
                "ticket": {
                    "number": "12",
                    "channel": "table",
                    "table_label": "T4",
                    "items": [{
                        "product_id": "prod-1",
                        "id": "item-1",
                        "name": "Tortilla",
                        "qty": 2,
                        "note": "no onion",
                        "modifiers": ["with bread"],
                    }],
                },
            }),
            write_back: write_back::<OrderItemsSent>,
        },
        Sample {
            event_type: "table.called",
            producer: "ordering",
            data: json!({ "table_id": "table-4", "table_label": "T4", "kind": "waiter" }),
            write_back: write_back::<TableCalled>,
        },
        Sample {
            event_type: "payment.succeeded",
            producer: "payments",
            data: json!({
                "payment_id": "pay-1",
                "order_id": "ord-1",
                "method": "cash",
                "amount_cents": 1250,
            }),
            write_back: write_back::<PaymentSucceeded>,
        },
        Sample {
            event_type: "payment.refunded",
            producer: "payments",
            data: json!({
                "refund_id": "ref-1",
                "payment_id": "pay-1",
                "order_id": "ord-1",
                "method": "cash",
                "amount_cents": 1250,
            }),
            write_back: write_back::<PaymentRefunded>,
        },
        Sample {
            event_type: "payment.failed",
            producer: "payments",
            data: json!({
                "payment_id": "pay-1",
                "order_id": "ord-1",
                "reason": "card declined",
            }),
            write_back: write_back::<PaymentFailed>,
        },
        Sample {
            event_type: "payment.requested",
            producer: "ordering",
            data: json!({ "order_id": "ord-1", "amount_cents": 1250 }),
            write_back: write_back::<PaymentRequested>,
        },
        Sample {
            event_type: "payment.refund_requested",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "payment_id": "pay-1",
                "amount_cents": 1250,
                "reason": "payment_after_timeout",
            }),
            write_back: write_back::<PaymentRefundRequested>,
        },
        Sample {
            event_type: "shift.closed",
            producer: "payments",
            data: json!({
                "shift_id": "shift-1",
                "expected_cash_cents": 25000,
                "counted_cash_cents": 24950,
            }),
            write_back: write_back::<ShiftClosed>,
        },
        Sample {
            event_type: "payment.comped",
            producer: "payments",
            data: json!({
                "comp_id": "comp-1",
                "order_id": "ord-1",
                "kind": "amount",
                "amount_cents": 300,
                "reason": "long_wait",
                "settled": false,
            }),
            write_back: write_back::<PaymentComped>,
        },
        Sample {
            event_type: "payment_method.saved",
            producer: "payments",
            data: json!({
                "customer_id": "user-1",
                "provider_pm_id": "pm_1",
                "brand": "visa",
                "last4": "4242",
            }),
            write_back: write_back::<PaymentMethodSaved>,
        },
        Sample {
            event_type: "payment_method.removed",
            producer: "payments",
            data: json!({ "customer_id": "user-1", "provider_pm_id": "pm_1" }),
            write_back: write_back::<PaymentMethodRemoved>,
        },
        Sample {
            event_type: "gift_card.paid",
            producer: "payments",
            data: json!({
                "gift_card_id": "gift-1",
                "payment_id": "pay-1",
                "amount_cents": 2500,
            }),
            write_back: write_back::<GiftCardPaid>,
        },
    ]
}
