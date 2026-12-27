//! Asks the app for credentials through `auth_challenge` events and remembers what it answered.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nativeview_abi::{NvModStatus, rust_module_event_sink};

use crate::error::HttpError;
use crate::framing::IoGuard;
use crate::spec::{
    AuthChallenge, AuthChallengeDecision, HttpAuthChallengeKind, HttpAuthDecisionKind,
    HttpClientIdentity, HttpHeader, push_http_auth_challenge,
};

use super::Asker;

/// Maximum retries for each protection space on one hop.
pub(crate) const MAX_AUTH_ATTEMPTS: u32 = 5;

/// Longest wait for an answer of the app.
const MAX_PATIENCE: Duration = Duration::from_secs(30);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Credential {
    pub username: String,
    pub password: String,
}

/// What the app decided about a challenge.
pub(crate) enum Answer {
    Credential(Credential),
    Identity(HttpClientIdentity),
    /// Go on without; the caller gets the server's refusal.
    Decline,
}

/// Where a credential is valid.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Space {
    session_id: u64,
    by_proxy: bool,
    host: String,
    port: u16,
    realm: Option<String>,
}

impl Space {
    fn of(challenge: &AuthChallenge) -> Self {
        Self {
            session_id: challenge.session_id,
            by_proxy: challenge.kind == HttpAuthChallengeKind::Proxy,
            host: crate::url::lowercase_key(&challenge.host),
            port: challenge.port,
            realm: challenge.realm.clone(),
        }
    }
}

/// Challenges of all sessions.
#[derive(Default)]
pub(crate) struct Challenges {
    next_id: AtomicU64,
    /// Open challenges; the value is set once the app has answered.
    open: Mutex<HashMap<u64, Option<AuthChallengeDecision>>>,
    answered: Condvar,
    accepted: Mutex<HashMap<Space, Credential>>,
}

impl Challenges {
    /// Returns the credential for `challenge`, asking the app unless an earlier answer still stands.
    pub(crate) fn credential(
        &self,
        challenge: AuthChallenge,
        guard: IoGuard<'_>,
    ) -> Result<Option<Credential>, HttpError> {
        let space = Space::of(&challenge);
        if challenge.previous_failure_count == 0
            && let Some(known) = self.accepted().get(&space)
        {
            return Ok(Some(known.clone()));
        }
        self.accepted().remove(&space);
        let Answer::Credential(credential) = self.ask(challenge, guard)? else {
            return Ok(None);
        };
        self.accepted().insert(space, credential.clone());
        Ok(Some(credential))
    }

    /// Emits `challenge` and waits for the decision. Nobody listening or answering in time counts as
    /// declining.
    pub(crate) fn ask(
        &self,
        mut challenge: AuthChallenge,
        guard: IoGuard<'_>,
    ) -> Result<Answer, HttpError> {
        if rust_module_event_sink().emit_fn.is_none() {
            return Ok(Answer::Decline);
        }
        // Leaves enough of the total limit to finish the request without an answer.
        let patience =
            MAX_PATIENCE.min(guard.deadline.saturating_duration_since(Instant::now()) / 2);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        challenge.challenge_id = id;
        self.open().insert(id, None);
        if push_http_auth_challenge(challenge) != NvModStatus::Ok {
            self.open().remove(&id);
            return Ok(Answer::Decline);
        }
        let decision = self.wait(id, Instant::now() + patience, guard);
        self.open().remove(&id);
        let Some(decision) = decision? else {
            return Ok(Answer::Decline);
        };
        Ok(match decision.decision {
            HttpAuthDecisionKind::CancelProtectionSpace => return Err(HttpError::Cancelled),
            HttpAuthDecisionKind::UseCredential => {
                match (decision.client_identity, decision.username) {
                    (Some(identity), _) => Answer::Identity(identity),
                    (None, Some(username)) => Answer::Credential(Credential {
                        username,
                        password: decision.password.unwrap_or_default(),
                    }),
                    (None, None) => Answer::Decline,
                }
            }
            HttpAuthDecisionKind::PerformDefaultHandling | HttpAuthDecisionKind::Reject => {
                Answer::Decline
            }
        })
    }

    fn wait(
        &self,
        id: u64,
        until: Instant,
        guard: IoGuard<'_>,
    ) -> Result<Option<AuthChallengeDecision>, HttpError> {
        const SLICE: Duration = Duration::from_millis(50);
        let mut open = self.open();
        loop {
            guard.check()?;
            if open.get(&id).is_some_and(Option::is_some) {
                return Ok(open.remove(&id).flatten());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            open = self
                .answered
                .wait_timeout(open, left.min(SLICE))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    pub(crate) fn respond(
        &self,
        id: u64,
        decision: AuthChallengeDecision,
    ) -> Result<(), NvModStatus> {
        match self.open().get_mut(&id) {
            Some(slot @ None) => *slot = Some(decision),
            _ => return Err(NvModStatus::NotFound),
        }
        self.answered.notify_all();
        Ok(())
    }

    /// Forgets the credentials given to a session.
    pub(crate) fn close_session(&self, session_id: u64) {
        self.accepted()
            .retain(|space, _| space.session_id != session_id);
    }

    fn open(&self) -> MutexGuard<'_, HashMap<u64, Option<AuthChallengeDecision>>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn accepted(&self) -> MutexGuard<'_, HashMap<Space, Credential>> {
        self.accepted.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A supported Basic offer, even when the server also advertises other schemes.
pub(crate) fn basic_realm(headers: &[HttpHeader], asker: Asker) -> Option<Option<String>> {
    offered(headers, asker)
        .find(|(scheme, _)| scheme.eq_ignore_ascii_case("basic"))
        .map(|(_, realm)| realm)
}

fn offered(headers: &[HttpHeader], asker: Asker) -> impl Iterator<Item = (String, Option<String>)> {
    let name = match asker {
        Asker::Origin => "www-authenticate",
        Asker::Proxy => "proxy-authenticate",
    };
    headers
        .iter()
        .filter(move |h| h.name.eq_ignore_ascii_case(name))
        .flat_map(|h| offers(&h.value))
}

/// The strongest scheme `asker` offers in a `401` or `407` and its realm.
pub(crate) fn strongest(
    headers: &[HttpHeader],
    asker: Asker,
) -> Option<(HttpAuthChallengeKind, Option<String>)> {
    let offers: Vec<_> = offered(headers, asker).collect();
    [
        ("negotiate", HttpAuthChallengeKind::Negotiate),
        ("ntlm", HttpAuthChallengeKind::Ntlm),
        ("digest", HttpAuthChallengeKind::Digest),
        ("basic", HttpAuthChallengeKind::Basic),
    ]
    .into_iter()
    .find_map(|(scheme, kind)| {
        let (_, realm) = offers
            .iter()
            .find(|(offered, _)| offered.eq_ignore_ascii_case(scheme))?;
        Some((kind, realm.clone()))
    })
}

/// Splits a header value into its schemes with their realms (RFC 9110 §11.6.1).
fn offers(value: &str) -> Vec<(String, Option<String>)> {
    let mut found: Vec<(String, Option<String>)> = Vec::new();
    for item in split_unquoted(value) {
        // A scheme is a token followed by a space or nothing; a parameter has `=` after its name.
        let (head, rest) = item.split_once([' ', '\t']).unwrap_or((item, ""));
        let parameter = if head.contains('=') || rest.trim_start().starts_with('=') {
            item
        } else {
            found.push((head.to_owned(), None));
            rest
        };
        if let Some((name, value)) = parameter.split_once('=')
            && name.trim().eq_ignore_ascii_case("realm")
            && let Some((_, realm @ None)) = found.last_mut()
        {
            *realm = Some(unquote(value.trim()));
        }
    }
    found
}

/// Splits at commas outside of quoted strings.
fn split_unquoted(value: &str) -> impl Iterator<Item = &str> {
    let (mut quoted, mut escaped) = (false, false);
    value
        .split(move |c: char| {
            if escaped {
                escaped = false;
            } else {
                match c {
                    '\\' if quoted => escaped = true,
                    '"' => quoted = !quoted,
                    ',' => return !quoted,
                    _ => {}
                }
            }
            false
        })
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

fn unquote(value: &str) -> String {
    let Some(inner) = value.strip_prefix('"') else {
        return value.to_owned();
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, value: &str) -> HttpHeader {
        HttpHeader {
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn the_strongest_offered_scheme_wins() {
        use HttpAuthChallengeKind::{Basic, Digest, Negotiate, Ntlm};
        let origin = |values: &[&str]| {
            let headers: Vec<_> = values
                .iter()
                .map(|v| header("WWW-Authenticate", v))
                .collect();
            strongest(&headers, Asker::Origin)
        };
        let realm = |r: &str| Some(r.to_owned());
        assert_eq!(
            origin(&["Basic realm=\"a, b\""]),
            Some((Basic, realm("a, b")))
        );
        assert_eq!(
            origin(&["Basic realm=\"say \\\"hi\\\"\", charset=\"UTF-8\""]),
            Some((Basic, realm("say \"hi\"")))
        );
        assert_eq!(
            origin(&["basic realm=one, Digest nonce=\"x,Basic\", qop=\"auth\", realm = two"]),
            Some((Digest, realm("two")))
        );
        assert_eq!(origin(&["Basic realm=x", "NTLM"]), Some((Ntlm, None)));
        assert_eq!(origin(&["NTLM, Negotiate"]), Some((Negotiate, None)));
        assert_eq!(
            origin(&["Negotiate oRQwEqADCgEB=="]),
            Some((Negotiate, None))
        );
        assert_eq!(origin(&["Bearer realm=\"Basic\""]), None);
        assert_eq!(origin(&["", ",,", "=", "realm=x"]), None);
        assert_eq!(origin(&[]), None);
        // Each side is answered on its own.
        let proxy = [header("proxy-authenticate", "Basic realm=p")];
        assert_eq!(strongest(&proxy, Asker::Origin), None);
        assert_eq!(strongest(&proxy, Asker::Proxy), Some((Basic, realm("p"))));
    }

    #[test]
    fn only_open_challenges_take_one_answer() {
        let challenges = Challenges::default();
        let decision = || AuthChallengeDecision {
            decision: HttpAuthDecisionKind::Reject,
            username: None,
            password: None,
            client_identity: None,
        };
        assert_eq!(
            challenges.respond(1, decision()),
            Err(NvModStatus::NotFound)
        );
        challenges.open().insert(1, None);
        assert_eq!(challenges.respond(1, decision()), Ok(()));
        assert_eq!(
            challenges.respond(1, decision()),
            Err(NvModStatus::NotFound)
        );
    }
}
