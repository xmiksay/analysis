//! Blobs: content-addressed objects of a space in the [`Storage`]
//! (`{space_id}/blobs/{sha256}`, the same bytes once per space) and their
//! `blobs` rows, which the records keeping them reference (`media`,
//! attachments and their figures).
//!
//! Writing one ([`service`]): the row first ([`service::put`], upserted and
//! committed: from then on the [`gc`] keeps the object), then the object
//! (always written), then the reference in the caller's transaction, which
//! locks the row ([`service::keep`]). The [`gc`] removes what nothing holds.
//!
//! [`Storage`]: crate::storage::Storage

pub mod gc;
pub mod repo;
pub mod service;
