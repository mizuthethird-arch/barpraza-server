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
            required: &[
                "order_id",
                "number",
                "channel",
                "total_cents",
                "pickup_at",
                "items/0/variant_id",
                "items/0/name",
                "items/0/qty",
            ],
            nullable: &[
                "customer_email",
                "customer_id",
                "customer_name",
                "promotion_id",
                "customer_phone",
            ],
            not_negative: &["discount_cents", "items/0/qty"],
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
            required: &["order_id", "from", "to", "actor_kind"],
            nullable: &[],
            not_negative: &[],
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
            required: &["order_id", "reason", "cancelled_by"],
            nullable: &["reason", "cancelled_by"],
            not_negative: &[],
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
            required: &[
                "order_id",
                "customer_id",
                "total_cents",
                "vat_lines/0/vat_rate_bp",
                "vat_lines/0/total_cents",
            ],
            nullable: &["customer_id"],
            not_negative: &["vat_lines/0/vat_rate_bp"],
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
            required: &[
                "order_id",
                "item_ids",
                "station",
                "ticket/number",
                "ticket/channel",
                "ticket/table_label",
                "ticket/items",
                "ticket/items/0/id",
                "ticket/items/0/name",
                "ticket/items/0/qty",
                "ticket/items/0/note",
            ],
            nullable: &["ticket/table_label", "ticket/items/0/note"],
            not_negative: &["ticket/items/0/qty"],
            write_back: write_back::<OrderItemsSent>,
        },
        Sample {
            event_type: "table.called",
            producer: "ordering",
            data: json!({ "table_id": "table-4", "table_label": "T4", "kind": "waiter" }),
            required: &["table_id", "table_label", "kind"],
            nullable: &[],
            not_negative: &[],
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
            required: &["payment_id", "order_id", "method", "amount_cents"],
            nullable: &[],
            not_negative: &[],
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
            required: &[
                "refund_id",
                "payment_id",
                "order_id",
                "method",
                "amount_cents",
            ],
            nullable: &[],
            not_negative: &[],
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
            required: &["payment_id", "order_id", "reason"],
            nullable: &["reason"],
            not_negative: &[],
            write_back: write_back::<PaymentFailed>,
        },
        Sample {
            event_type: "payment.requested",
            producer: "ordering",
            data: json!({ "order_id": "ord-1", "amount_cents": 1250 }),
            required: &["order_id", "amount_cents"],
            nullable: &[],
            not_negative: &["amount_cents"],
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
            required: &["order_id", "payment_id", "amount_cents", "reason"],
            nullable: &[],
            not_negative: &["amount_cents"],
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
            required: &["shift_id", "expected_cash_cents", "counted_cash_cents"],
            nullable: &[],
            not_negative: &[],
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
            required: &[
                "comp_id",
                "order_id",
                "kind",
                "amount_cents",
                "reason",
                "settled",
            ],
            nullable: &[],
            not_negative: &[],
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
            required: &["customer_id", "provider_pm_id", "brand", "last4"],
            nullable: &["customer_id"],
            not_negative: &[],
            write_back: write_back::<PaymentMethodSaved>,
        },
        Sample {
            event_type: "payment_method.removed",
            producer: "payments",
            data: json!({ "customer_id": "user-1", "provider_pm_id": "pm_1" }),
            required: &["customer_id", "provider_pm_id"],
            nullable: &["customer_id"],
            not_negative: &[],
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
            required: &["gift_card_id", "payment_id", "amount_cents"],
            nullable: &[],
            not_negative: &[],
            write_back: write_back::<GiftCardPaid>,
        },
    ]
}
