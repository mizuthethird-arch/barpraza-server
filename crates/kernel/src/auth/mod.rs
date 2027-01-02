//! Who sends a request, and what this person may do.

pub mod guards;
pub mod identity;
pub mod jwks;
pub mod session_denylist;

pub use guards::{AnyStaff, Permission, RequireCustomer, RequireStaff};
pub use identity::{Auth, AuthCookies, Identity, IdentityKind};
pub use jwks::{Audience, Claims, KeySource, KeysFuture, PublicKey, TokenVerifier};
pub use session_denylist::{RevokedSessions, SessionDenylist};
