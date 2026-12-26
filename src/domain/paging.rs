//! `limit` / `offset` of the lists and the paged response.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::AppError;

pub const LIMIT_DEFAULT: u64 = 50;
pub const LIMIT_MAX: u64 = 200;

/// `limit` (1..=200, default 50) and `offset` of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub limit: u64,
    pub offset: u64,
}

impl Page {
    pub fn new(limit: Option<u64>, offset: Option<u64>) -> Result<Self, AppError> {
        Self::bounded(limit, offset, LIMIT_DEFAULT, LIMIT_MAX)
    }

    /// `limit` in 1..=`max`, `default` when omitted.
    pub fn bounded(
        limit: Option<u64>,
        offset: Option<u64>,
        default: u64,
        max: u64,
    ) -> Result<Self, AppError> {
        let limit = limit.unwrap_or(default);
        if limit == 0 || limit > max {
            return Err(AppError::field("limit", "out_of_range"));
        }
        Ok(Self {
            limit,
            offset: offset.unwrap_or(0),
        })
    }
}

/// One page of a list and the number of all matching items.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub total: u64,
}

impl<T> Paged<T> {
    /// A whole list as one page.
    pub fn all(items: Vec<T>) -> Self {
        Self {
            total: items.len() as u64,
            items,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_bounds() {
        assert_eq!(
            Page::new(None, None).expect("default"),
            Page {
                limit: 50,
                offset: 0
            }
        );
        assert!(Page::new(Some(200), Some(5)).is_ok());
        assert!(Page::new(Some(0), None).is_err());
        assert!(Page::new(Some(201), None).is_err());
        assert_eq!(
            Page::bounded(None, None, 20, 50).expect("default").limit,
            20
        );
        assert!(Page::bounded(Some(51), None, 20, 50).is_err());
    }

    #[test]
    fn a_whole_list_is_one_page() {
        let p = Paged::all(vec!["a", "b"]);
        assert_eq!((p.items, p.total), (vec!["a", "b"], 2));
    }
}
