//! The calls to notify.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::PortFuture;

/// `Refused(send_failed)` means: the provider said no. When it did not answer, or failed itself, the
/// result is `Unavailable`.
pub trait NotifyPort: Send + Sync {
    /// The same key never sends twice and gives the same answer. It stays `Unavailable` as long as
    /// nobody knows if the message went out.
    /// For a push `to` is the id of the customer. `Refused(validation_error)`, also when a variable
    /// of the template is missing, `Refused(no_device)` or `Refused(send_failed)`.
    fn send_direct<'a>(
        &'a self,
        key: &'a str,
        message: DirectMessage,
    ) -> PortFuture<'a, NotificationId>;

    /// The key works as in `send_direct`. `Refused(validation_error)` or `Refused(send_failed)`.
    fn send_message<'a>(
        &'a self,
        key: &'a str,
        message: SupplierMessage,
    ) -> PortFuture<'a, NotificationId>;

    /// The order is the key: there is one request for an order, also with another `review_url`.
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

/// A template for one person. Its variables hold codes and links: they never reach a log, and
/// `{:?}` shows neither them nor the address.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectMessage {}

/// A written message for a supplier. `{:?}` shows neither the address nor the words.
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
