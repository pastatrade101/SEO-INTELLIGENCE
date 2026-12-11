//! Authorization model (permissions, organization access) and a small
//! in-memory rate limiter. Authentication flows live in the API crate, which
//! owns the HTTP extractors; this crate holds the HTTP-independent rules.

pub mod ratelimit;

use std::collections::HashSet;
use std::fmt;

use serde::Serialize;
use uuid::Uuid;

/// Every permission the platform checks. Roles map to sets of these in the
/// `role_permissions` table; unknown strings in the DB are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Permission {
    OrgRead,
    OrgManage,
    MembersRead,
    MembersManage,
    ProjectsRead,
    ProjectsManage,
    AgentsRead,
    AgentsManage,
    JobsRead,
    JobsManage,
    AuditRead,
}

impl Permission {
    pub const ALL: [Permission; 11] = [
        Permission::OrgRead,
        Permission::OrgManage,
        Permission::MembersRead,
        Permission::MembersManage,
        Permission::ProjectsRead,
        Permission::ProjectsManage,
        Permission::AgentsRead,
        Permission::AgentsManage,
        Permission::JobsRead,
        Permission::JobsManage,
        Permission::AuditRead,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Permission::OrgRead => "org.read",
            Permission::OrgManage => "org.manage",
            Permission::MembersRead => "members.read",
            Permission::MembersManage => "members.manage",
            Permission::ProjectsRead => "projects.read",
            Permission::ProjectsManage => "projects.manage",
            Permission::AgentsRead => "agents.read",
            Permission::AgentsManage => "agents.manage",
            Permission::JobsRead => "jobs.read",
            Permission::JobsManage => "jobs.manage",
            Permission::AuditRead => "audit.read",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forbidden(pub Permission);

/// A user's verified access to one organization. Constructed only from a
/// membership row (or platform-admin status) loaded for the authenticated user.
#[derive(Debug, Clone)]
pub struct OrgAccess {
    pub org_id: Uuid,
    pub user_id: Uuid,
    pub role: String,
    pub rank: i32,
    permissions: HashSet<Permission>,
}

/// Rank of the owner role in the seed data.
pub const OWNER_RANK: i32 = 400;

impl OrgAccess {
    pub fn from_membership(
        org_id: Uuid,
        user_id: Uuid,
        role: String,
        rank: i32,
        permissions: &[String],
    ) -> Self {
        Self {
            org_id,
            user_id,
            role,
            rank,
            permissions: permissions
                .iter()
                .filter_map(|p| Permission::parse(p))
                .collect(),
        }
    }

    /// Platform administrators act with owner permissions in every organization.
    pub fn platform_admin(org_id: Uuid, user_id: Uuid) -> Self {
        Self {
            org_id,
            user_id,
            role: "platform_admin".into(),
            rank: OWNER_RANK,
            permissions: Permission::ALL.into_iter().collect(),
        }
    }

    pub fn has(&self, p: Permission) -> bool {
        self.permissions.contains(&p)
    }

    pub fn require(&self, p: Permission) -> Result<(), Forbidden> {
        if self.has(p) {
            Ok(())
        } else {
            Err(Forbidden(p))
        }
    }

    /// A member may only grant or change roles ranked at or below their own,
    /// and only owners may touch owner memberships.
    pub fn can_assign_rank(&self, target_rank: i32) -> bool {
        self.has(Permission::MembersManage) && target_rank <= self.rank
    }

    pub fn permissions(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.permissions.iter().map(|p| p.as_str()).collect();
        v.sort_unstable();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_strings_round_trip() {
        for p in Permission::ALL {
            assert_eq!(Permission::parse(p.as_str()), Some(p));
        }
        assert_eq!(Permission::parse("root"), None);
    }

    #[test]
    fn access_checks() {
        let viewer = OrgAccess::from_membership(
            Uuid::nil(),
            Uuid::nil(),
            "viewer".into(),
            100,
            &["projects.read".into(), "bogus".into()],
        );
        assert!(viewer.require(Permission::ProjectsRead).is_ok());
        assert_eq!(
            viewer.require(Permission::ProjectsManage),
            Err(Forbidden(Permission::ProjectsManage))
        );
        assert!(
            !viewer.can_assign_rank(100),
            "viewer cannot manage members at all"
        );

        let admin = OrgAccess::from_membership(
            Uuid::nil(),
            Uuid::nil(),
            "admin".into(),
            300,
            &["members.manage".into()],
        );
        assert!(admin.can_assign_rank(300));
        assert!(
            !admin.can_assign_rank(OWNER_RANK),
            "admin cannot create owners"
        );

        let pa = OrgAccess::platform_admin(Uuid::nil(), Uuid::nil());
        assert!(Permission::ALL.iter().all(|p| pa.has(*p)));
    }
}
