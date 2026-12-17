//! Space roles and the pure rules of who may grant or change what.
//! Rules needing the database (the last owner) are checked by the callers
//! under a lock of the space row.

use sea_orm::{DeriveActiveEnum, EnumIter};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::AppError;

/// `viewer < editor < admin < owner`. A space has one or more owners.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    ToSchema,
    EnumIter,
    DeriveActiveEnum,
)]
#[serde(rename_all = "lowercase")]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "lowercase")]
pub enum Role {
    Viewer,
    Editor,
    Admin,
    Owner,
}

impl Role {
    /// For the `Need<RANK>` extractors (const generics cannot take an enum).
    pub const fn rank(self) -> u8 {
        self as u8
    }

    pub const fn from_rank(rank: u8) -> Self {
        match rank {
            0 => Self::Viewer,
            1 => Self::Editor,
            2 => Self::Admin,
            _ => Self::Owner,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
            Self::Admin => "admin",
            Self::Owner => "owner",
        }
    }
}

/// Invitations: `role` ≤ the inviter's role (an owner may invite owners).
pub fn check_invite(actor: Role, role: Role) -> Result<(), AppError> {
    if actor >= Role::Admin && role <= actor {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// API tokens: never `owner` (422), never above the creator's role (403).
pub fn check_token_role(actor: Role, role: Role) -> Result<(), AppError> {
    if role == Role::Owner {
        return Err(AppError::field("role", "owner_not_allowed"));
    }
    check_invite(actor, role)
}

/// Changing `target`'s role to `new`: admin+, never above the actor's own
/// role, and only owners touch owners. The last-owner rule comes on top.
pub fn check_role_change(actor: Role, target: Role, new: Role) -> Result<(), AppError> {
    let touches_owner = target == Role::Owner || new == Role::Owner;
    if actor >= Role::Admin && new <= actor && (!touches_owner || actor == Role::Owner) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// Removing `target`: anyone may leave; removing others needs admin+, and
/// only owners remove owners. The last-owner rule comes on top.
pub fn check_remove(actor: Role, is_self: bool, target: Role) -> Result<(), AppError> {
    if is_self || (actor >= Role::Admin && (target != Role::Owner || actor == Role::Owner)) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// `true` when taking `target` away from the owners (demotion, removal,
/// leaving) would leave the space with `owners` owners → none.
pub fn drops_last_owner(target: Role, new: Option<Role>, owners: u64) -> bool {
    target == Role::Owner && new != Some(Role::Owner) && owners <= 1
}

#[cfg(test)]
mod tests {
    use super::Role::*;
    use super::*;

    const ALL: [Role; 4] = [Viewer, Editor, Admin, Owner];

    #[test]
    fn roles_are_ordered_and_round_trip_ranks() {
        assert!(Viewer < Editor && Editor < Admin && Admin < Owner);
        for r in ALL {
            assert_eq!(Role::from_rank(r.rank()), r);
        }
        assert_eq!(
            serde_json::to_value(Admin).expect("json"),
            serde_json::json!("admin")
        );
    }

    #[test]
    fn invite_needs_admin_and_caps_at_own_role() {
        assert!(check_invite(Viewer, Viewer).is_err());
        assert!(check_invite(Editor, Viewer).is_err());
        assert!(check_invite(Admin, Admin).is_ok());
        assert!(check_invite(Admin, Owner).is_err());
        assert!(check_invite(Owner, Owner).is_ok());
    }

    #[test]
    fn token_never_owner() {
        assert!(matches!(
            check_token_role(Owner, Owner),
            Err(AppError::Validation(_))
        ));
        assert!(check_token_role(Owner, Admin).is_ok());
        assert!(matches!(
            check_token_role(Admin, Owner),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            check_token_role(Editor, Viewer),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn role_change_matrix() {
        for actor in ALL {
            for target in ALL {
                for new in ALL {
                    let allowed = check_role_change(actor, target, new).is_ok();
                    let expected = match actor {
                        Viewer | Editor => false,
                        Admin => target != Owner && new != Owner,
                        Owner => true,
                    };
                    assert_eq!(allowed, expected, "{actor:?} sets {target:?} → {new:?}");
                }
            }
        }
    }

    #[test]
    fn remove_matrix() {
        for actor in ALL {
            for target in ALL {
                assert!(check_remove(actor, true, target).is_ok(), "self leave");
                let expected = actor == Owner || (actor == Admin && target != Owner);
                assert_eq!(
                    check_remove(actor, false, target).is_ok(),
                    expected,
                    "{actor:?} removes {target:?}"
                );
            }
        }
    }

    #[test]
    fn last_owner_rule() {
        assert!(drops_last_owner(Owner, None, 1));
        assert!(drops_last_owner(Owner, Some(Admin), 1));
        assert!(!drops_last_owner(Owner, Some(Owner), 1));
        assert!(!drops_last_owner(Owner, None, 2));
        assert!(!drops_last_owner(Admin, None, 1));
    }
}
