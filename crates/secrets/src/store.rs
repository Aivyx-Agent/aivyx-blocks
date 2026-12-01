//! Secret values, their metadata, the storage trait and an in-memory store.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::binding::{Binding, BindingError};
use crate::handle::{MIN_VALUE_LEN, handle, is_valid_name};

/// A secret's value: zeroized on drop, never printed.
#[derive(Clone)]
pub struct SecretValue(Zeroizing<String>);

impl SecretValue {
    pub fn new(value: String) -> Result<SecretValue, StoreError> {
        if value.chars().count() < MIN_VALUE_LEN {
            return Err(StoreError::TooShort);
        }
        Ok(SecretValue(Zeroizing::new(value)))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue(***)")
    }
}

/// Everything about a secret except its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub binding: Binding,
    /// Unix milliseconds.
    pub created_at: u64,
    #[serde(default)]
    pub last_used: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(
        "invalid secret name `{0}`: use a-z, 0-9, `.`, `_`, `-` (starting with a letter or digit), at most 64"
    )]
    InvalidName(String),
    #[error("a secret value must be at least {MIN_VALUE_LEN} characters")]
    TooShort,
    #[error("invalid binding: {0}")]
    Binding(#[from] BindingError),
    #[error("no secret named {0}")]
    NotFound(String),
    #[error("secret store: {0}")]
    Backend(String),
}

#[async_trait::async_trait]
pub trait SecretStore: Send + Sync {
    async fn list(&self) -> Result<Vec<SecretInfo>, StoreError>;
    async fn get(&self, name: &str) -> Result<Option<(SecretInfo, SecretValue)>, StoreError>;
    /// Create or replace (keeps `created_at` when replacing).
    async fn set(&self, name: &str, value: SecretValue, binding: Binding)
    -> Result<(), StoreError>;
    async fn bind(&self, name: &str, binding: Binding) -> Result<(), StoreError>;
    /// `Ok(false)` when there was nothing to remove.
    async fn remove(&self, name: &str) -> Result<bool, StoreError>;
    /// Record a use (`last_used = now`). Best-effort for callers.
    async fn touch(&self, name: &str) -> Result<(), StoreError>;
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Shared checks every store runs before writing.
pub fn check_new(name: &str, binding: &Binding) -> Result<(), StoreError> {
    if !is_valid_name(name) {
        return Err(StoreError::InvalidName(name.to_string()));
    }
    binding.validate()?;
    Ok(())
}

/// An in-memory store, for tests and examples.
#[derive(Default)]
pub struct MemoryStore(Mutex<BTreeMap<String, (SecretInfo, SecretValue)>>);

#[async_trait::async_trait]
impl SecretStore for MemoryStore {
    async fn list(&self) -> Result<Vec<SecretInfo>, StoreError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .values()
            .map(|(i, _)| i.clone())
            .collect())
    }
    async fn get(&self, name: &str) -> Result<Option<(SecretInfo, SecretValue)>, StoreError> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    async fn set(
        &self,
        name: &str,
        value: SecretValue,
        binding: Binding,
    ) -> Result<(), StoreError> {
        check_new(name, &binding)?;
        let mut m = self.0.lock().unwrap();
        let created_at = m
            .get(name)
            .map(|(i, _)| i.created_at)
            .unwrap_or_else(now_ms);
        let info = SecretInfo {
            name: name.into(),
            binding,
            created_at,
            last_used: None,
        };
        m.insert(name.into(), (info, value));
        Ok(())
    }
    async fn bind(&self, name: &str, binding: Binding) -> Result<(), StoreError> {
        binding.validate()?;
        let mut m = self.0.lock().unwrap();
        let (info, _) = m
            .get_mut(name)
            .ok_or_else(|| StoreError::NotFound(name.into()))?;
        info.binding = binding;
        Ok(())
    }
    async fn remove(&self, name: &str) -> Result<bool, StoreError> {
        Ok(self.0.lock().unwrap().remove(name).is_some())
    }
    async fn touch(&self, name: &str) -> Result<(), StoreError> {
        if let Some((info, _)) = self.0.lock().unwrap().get_mut(name) {
            info.last_used = Some(now_ms());
        }
        Ok(())
    }
}

/// The system-prompt block naming each secret and where it may go.
pub fn prompt_block(infos: &[SecretInfo]) -> Option<String> {
    if infos.is_empty() {
        return None;
    }
    let mut out = String::from(
        "Secrets: write a secret's handle where its value belongs; the value is filled in \
         when the tool runs and you never see it. A handle works only in the tools listed \
         for its secret; don't copy handles into task lists, notes or memory.\n",
    );
    for i in infos {
        let b = &i.binding;
        let mut line = format!("- {}: tools {}", handle(&i.name), b.tools.join(", "));
        for (label, list) in [
            ("hosts", &b.hosts),
            ("URLs", &b.url_prefixes),
            ("paths", &b.paths),
            ("commands", &b.commands),
        ] {
            if !list.is_empty() {
                line.push_str(&format!("; {label} {}", list.join(", ")));
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bind(tools: &[&str]) -> Binding {
        Binding {
            tools: tools.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn values_have_a_minimum_and_never_print() {
        assert!(matches!(
            SecretValue::new("abc".into()),
            Err(StoreError::TooShort)
        ));
        let v = SecretValue::new("hunter22".into()).unwrap();
        assert_eq!(v.expose(), "hunter22");
        assert_eq!(format!("{v:?}"), "SecretValue(***)");
    }

    #[tokio::test]
    async fn memory_store_round_trips_and_validates() {
        let s = MemoryStore::default();
        assert!(
            s.set(
                "Bad",
                SecretValue::new("123456".into()).unwrap(),
                bind(&["t"])
            )
            .await
            .is_err()
        );
        assert!(
            s.set("ok", SecretValue::new("123456".into()).unwrap(), bind(&[]))
                .await
                .is_err()
        );
        s.set(
            "ok",
            SecretValue::new("123456".into()).unwrap(),
            bind(&["t"]),
        )
        .await
        .unwrap();
        let (info, v) = s.get("ok").await.unwrap().unwrap();
        assert_eq!((info.name.as_str(), v.expose()), ("ok", "123456"));
        s.bind("ok", bind(&["u"])).await.unwrap();
        s.touch("ok").await.unwrap();
        let list = s.list().await.unwrap();
        assert_eq!(list[0].binding, bind(&["u"]));
        assert!(list[0].last_used.is_some());
        assert!(s.remove("ok").await.unwrap());
        assert!(!s.remove("ok").await.unwrap());
        assert!(matches!(
            s.bind("ok", bind(&["u"])).await,
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn the_prompt_block_names_secrets_and_where_they_go() {
        assert_eq!(prompt_block(&[]), None);
        let mut b = bind(&["ssh.exec", "kvm.*"]);
        b.hosts = vec!["192.168.8.201".into()];
        let info = SecretInfo {
            name: "kvm-admin".into(),
            binding: b,
            created_at: 0,
            last_used: None,
        };
        let text = prompt_block(&[info]).unwrap();
        assert!(text.contains("{{secret:kvm-admin}}"), "{text}");
        assert!(
            text.contains("ssh.exec, kvm.*") && text.contains("192.168.8.201"),
            "{text}"
        );
        assert!(
            text.contains("only in the tools listed")
                && text.contains("task lists, notes or memory"),
            "{text}"
        );
    }
}
