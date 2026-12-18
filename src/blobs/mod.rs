//! Blobs: content-addressed objects of a space in the [`Storage`]
//! (`{space_id}/blobs/{sha256}`, the same bytes once per space) and their
//! `blobs` rows, which the records keeping them reference (`media`,
//! attachments and their figures).
//!
//! Writing one ([`service`]): the object first ([`service::put`], always
//! written — so its modification time is the upload's), then the row in the
//! caller's transaction ([`service::keep`], which locks it until commit) with
//! the record that references it. The [`gc`] removes what nothing holds.
//!
//! [`Storage`]: crate::storage::Storage

pub mod gc;
pub mod repo;
pub mod service;
