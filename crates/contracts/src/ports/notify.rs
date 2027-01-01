//! The calls to notify.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{FreeRow, PortFuture};

/// `Refused(send_failed)` means: the provider said no, or the message could not be built. When the
/// provider did not answer, or failed itself, the result is `Unavailable`.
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
    /// Else `Refused(send_failed)`, also when the text of the message is not stored, or
    /// `Refused(validation_error)`.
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
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectMessage {
    pub template: String,
    /// `email`, `sms` or `push`.
    pub channel: String,
    pub to: String,
    pub locale: String,
    pub variables: BTreeMap<String, String>,
}

impl fmt::Debug for DirectMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DirectMessage")
            .field("template", &self.template)
            .field("channel", &self.channel)
            .field("locale", &self.locale)
            .finish_non_exhaustive()
    }
}

/// A written message for a supplier. `{:?}` shows neither the address nor the words.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplierMessage {
    /// `email` or `whatsapp`.
    pub channel: String,
    pub to: String,
    pub subject: String,
    pub text: String,
}

impl fmt::Debug for SupplierMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SupplierMessage")
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

/// The id of a message that was sent: a text, not an object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotificationId(pub String);

/// What notify keeps about a customer: four lists of free rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerData {
    pub messages: Vec<FreeRow>,
    pub order_contacts: Vec<FreeRow>,
    pub consents: Vec<FreeRow>,
    pub devices: Vec<FreeRow>,
}
