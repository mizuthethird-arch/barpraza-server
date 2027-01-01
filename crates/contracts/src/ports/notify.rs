//! The calls to notify.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::PortFuture;

/// `Refused(send_failed)` means: the provider did not take the message or did not answer.
pub trait NotifyPort: Send + Sync {
    /// For a push `to` is the id of the customer. `Refused(validation_error)`, also when a variable
    /// of the template is missing, `Refused(no_device)` or `Refused(send_failed)`.
    fn send_direct(&self, message: DirectMessage) -> PortFuture<'_, NotificationId>;

    /// `Refused(validation_error)` or `Refused(send_failed)`.
    fn send_message(&self, message: SupplierMessage) -> PortFuture<'_, NotificationId>;

    /// `Refused(no_consent)` for a guest, without an address or without the marketing consent.
    /// Else `Refused(send_failed)` or `Refused(validation_error)`.
    fn send_review_request<'a>(
        &'a self,
        order_id: Uuid,
        review_url: &'a str,
    ) -> PortFuture<'a, NotificationId>;

    /// Empty lists for an unknown customer.
    fn customer_data<'a>(&'a self, user_id: &'a str) -> PortFuture<'a, CustomerData>;
}

/// A template for one person. Its variables hold codes and links: they never reach a log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectMessage {}

/// A written message for a supplier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplierMessage {}

/// The id of a message that was sent: a text, not an object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotificationId {}

/// What notify keeps about a customer: four lists of free rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerData {}
