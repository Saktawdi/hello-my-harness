//! Pending proposals are inert metadata. Only an explicit approval creates an encrypted grant.
use super::{Engine, Repo, Vault, cdp};
use crate::{
    Code, Result,
    registry::{Change, guard, hash, path_id, present, transaction},
};
use aes_gcm::aead::{OsRng, rand_core::RngCore};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorizationState {
    Pending,
    Approved,
    Expired,
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authorization {
    pub id: String,
    pub journey: String,
    pub origin: String,
    pub cdp: String,
    pub requested_at: i64,
    pub approved_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub state: AuthorizationState,
    pub worktree: String,
}

#[derive(Default, Serialize, Deserialize)]
struct History {
    items: Vec<Authorization>,
    #[serde(skip)]
    before: Option<Vec<u8>>,
}

fn history(repo: &Repo) -> Result<History> {
    let path = repo.vault.join("authorizations.json");
    guard(&path)?;
    if !present(&path)? {
        return Ok(History::default());
    }
    let before = std::fs::read(path)?;
    let mut data: History = serde_json::from_slice(&before)?;
    for item in &data.items {
        super::journey_name(&item.journey)?;
        if cdp::origin(&item.origin)? != item.origin
            || cdp::endpoint_metadata(&item.cdp)? != item.cdp
            || item.id.len() != 64
            || !item.id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(Code::ErrConfig.into());
        }
    }
    data.before = Some(before);
    Ok(data)
}

fn change(repo: &Repo, data: &History) -> Result<Change> {
    let path = repo.vault.join("authorizations.json");
    Ok(Change {
        path,
        before: data.before.clone(),
        after: Some(serde_json::to_vec_pretty(data)?),
    })
}

pub(super) fn pending_locked(
    repo: &Repo,
    journey: &str,
    origin: &str,
    cdp: &str,
) -> Result<Authorization> {
    repo.journey(journey)?;
    let origin = cdp::origin(origin)?;
    let cdp = cdp::endpoint_metadata(cdp)?;
    let worktree = path_id(&repo.root)?;
    let mut data = history(repo)?;
    if let Some(item) = data.items.iter().find(|item| {
        item.worktree == worktree
            && item.journey == journey
            && item.origin == origin
            && item.cdp == cdp
            && item.state == AuthorizationState::Pending
    }) {
        return Ok(item.clone());
    }
    if data.items.len() >= 10000 {
        return Err(Code::ErrBudget.into());
    }
    let mut random = [0; 32];
    OsRng
        .try_fill_bytes(&mut random)
        .map_err(super::vault::random_error)?;
    let item = Authorization {
        id: hash(random),
        journey: journey.into(),
        origin,
        cdp,
        requested_at: chrono::Utc::now().timestamp(),
        approved_at: None,
        expires_at: None,
        revoked_at: None,
        state: AuthorizationState::Pending,
        worktree,
    };
    data.items.push(item.clone());
    transaction(&[change(repo, &data)?], || Ok(()))?;
    Ok(item)
}

pub(super) fn recovery_change(repo: &Repo) -> Result<Change> {
    let mut data = history(repo)?;
    for item in &mut data.items {
        if item.state == AuthorizationState::Approved {
            item.state = AuthorizationState::Revoked;
            item.revoked_at = Some(chrono::Utc::now().timestamp());
        }
    }
    change(repo, &data)
}

pub(super) fn revocation_changes(
    repo: &Repo,
    id: Option<&str>,
    journey: Option<&str>,
) -> Result<(usize, Vec<Change>)> {
    let worktree = path_id(&repo.root)?;
    let mut data = history(repo)?;
    let mut scopes = std::collections::BTreeSet::new();
    let mut count = 0;
    for item in &mut data.items {
        if item.worktree == worktree
            && (id == Some(item.id.as_str()) || journey == Some(item.journey.as_str()))
            && item.state != AuthorizationState::Revoked
        {
            if item.state == AuthorizationState::Approved {
                scopes.insert(repo.scope_id(&item.journey)?);
            }
            item.state = AuthorizationState::Revoked;
            item.revoked_at = Some(chrono::Utc::now().timestamp());
            count += 1;
        }
    }
    if let Some(journey) = journey {
        scopes.insert(repo.scope_id(journey)?);
    }
    let mut changes = Vec::new();
    if count != 0 {
        changes.push(change(repo, &data)?);
    }
    if let Some(removal) = Vault::removals(
        repo,
        scopes
            .iter()
            .flat_map(|s| [format!("@permission/{s}"), format!("@storage/{s}")]),
    )? {
        changes.push(removal);
    }
    Ok((count, changes))
}

impl Engine {
    pub fn uat_authorization_request(
        &self,
        cwd: &Path,
        journey: &str,
        origin: &str,
        cdp: &str,
    ) -> Result<Authorization> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        pending_locked(&repo, journey, origin, cdp)
    }

    /// All states are returned so callers can render a queue, effective list and history.
    pub fn uat_authorizations(
        &self,
        cwd: &Path,
        journey: Option<&str>,
    ) -> Result<Vec<Authorization>> {
        let repo = self.uat_repo(cwd)?;
        let worktree = path_id(&repo.root)?;
        let _lock = self.lock()?;
        let now = chrono::Utc::now().timestamp();
        Ok(history(&repo)?
            .items
            .into_iter()
            .filter(|item| item.worktree == worktree && journey.is_none_or(|j| item.journey == j))
            .map(|mut item| {
                if item.state == AuthorizationState::Approved
                    && item.expires_at.is_some_and(|t| t <= now)
                {
                    item.state = AuthorizationState::Expired;
                }
                item
            })
            .collect())
    }

    /// The trusted UI or interactive CLI must obtain human approval before calling.
    /// A new approval replaces the previous isolated page for this worktree and journey.
    pub fn uat_authorization_approve(
        &self,
        cwd: &Path,
        expected: &Authorization,
        start: Option<&str>,
    ) -> Result<Authorization> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let mut data = history(&repo)?;
        let worktree = path_id(&repo.root)?;
        let position = data
            .items
            .iter()
            .position(|item| item.id == expected.id && item.worktree == worktree)
            .ok_or(Code::ErrArguments)?;
        if data.items[position] != *expected {
            return Err(
                Code::ErrDriftConflict.with(json!({"reason":"AUTHORIZATION_REQUEST_CHANGED"}))
            );
        }
        if data.items[position].state != AuthorizationState::Pending {
            return Err(Code::ErrConflict.with(json!({"reason":"REQUEST_NOT_PENDING"})));
        }
        let mut item = data.items[position].clone();
        let start = start.unwrap_or(&item.origin);
        if cdp::origin(start)? != item.origin {
            return Err(cdp::origin_error("REQUEST_ORIGIN_MISMATCH"));
        }
        let now = chrono::Utc::now().timestamp();
        for old in &mut data.items {
            if old.worktree == worktree
                && old.journey == item.journey
                && old.state == AuthorizationState::Approved
            {
                old.state = AuthorizationState::Revoked;
                old.revoked_at = Some(now);
            }
        }
        item.state = AuthorizationState::Approved;
        item.approved_at = Some(now);
        item.expires_at = Some(now + 3600);
        data.items[position] = item.clone();
        cdp::issue(&repo, &item, start, |vault| {
            transaction(&[vault.change()?, change(&repo, &data)?], || Ok(()))
        })?;
        Ok(item)
    }

    /// Revoke an ID or every request and grant belonging to a journey in this worktree.
    pub fn uat_authorization_revoke(
        &self,
        cwd: &Path,
        id: Option<&str>,
        journey: Option<&str>,
    ) -> Result<usize> {
        if id.is_some() == journey.is_some() {
            return Err(Code::ErrArguments.into());
        }
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let (count, changes) = revocation_changes(&repo, id, journey)?;
        transaction(&changes, || Ok(()))?;
        Ok(count)
    }
}
