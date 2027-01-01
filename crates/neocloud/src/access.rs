//! The JSON in which operators review and change what one app gets. No text from here has the value of a setting or a secret, also if it is in the wrong place.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::{
    manifest::{LONGEST_VAR, MOST_VARS, is_var_name},
    policy::{Capability, Policy, PolicyError, Report, SecretKey, SettingKind},
};

/// What an operator sends. All of it is made, or nothing.
#[derive(Default)]
pub struct AccessChange {
    grant: BTreeSet<Capability>,
    withdraw: BTreeSet<Capability>,
    /// `None` removes one.
    settings: BTreeMap<String, Option<String>>,
    secrets: BTreeMap<String, Option<String>>,
}

impl AccessChange {
    /// The errors name fields and places only, because anything else of a body can be a secret.
    pub fn parse(body: &[u8]) -> Result<Self, String> {
        let Ok(Value::Object(fields)) = serde_json::from_slice(body) else {
            return Err("the body must be a JSON object".to_owned());
        };
        let mut change = Self::default();
        for (field, value) in &fields {
            match field.as_str() {
                "grant" => change.grant = capabilities("grant", value)?,
                "withdraw" => change.withdraw = capabilities("withdraw", value)?,
                "settings" => change.settings = values("settings", value)?,
                "secrets" => change.secrets = values("secrets", value)?,
                _ => {
                    let problem =
                        "the body can only have `grant`, `withdraw`, `settings` and `secrets`";
                    return Err(problem.to_owned());
                }
            }
        }
        if !change.grant.is_disjoint(&change.withdraw) {
            return Err("`grant` and `withdraw` have a capability in common".to_owned());
        }
        let mut names = change.settings.keys();
        if names.any(|name| change.secrets.contains_key(name)) {
            return Err("`settings` and `secrets` have a name in common".to_owned());
        }
        Ok(change)
    }

    /// Finds what no policy can take, so that such a change need not wait for its turn. [`Self::apply`] can still fail after this.
    pub fn check(&self) -> Result<(), PolicyError> {
        let (mut set, mut removed) = (0, 0);
        for (name, value) in self.settings.iter().chain(&self.secrets) {
            if !is_var_name(name) {
                return Err(PolicyError::InvalidName);
            }
            match value {
                Some(value) if value.len() > LONGEST_VAR => {
                    return Err(PolicyError::TooLong(name.clone()));
                }
                Some(_) => set += 1,
                None => removed += 1,
            }
        }
        // Apart, because a change can replace all that an app has.
        if set > MOST_VARS || removed > MOST_VARS {
            return Err(PolicyError::TooMany);
        }
        Ok(())
    }

    /// An error can leave a part of the change in `policy`, which the caller then drops.
    pub fn apply(&self, policy: &mut Policy, key: Option<&SecretKey>) -> Result<(), PolicyError> {
        // Without any, this would be a decision to grant nothing.
        if !self.withdraw.is_empty() {
            policy.withdraw(&self.withdraw);
        }
        if !self.grant.is_empty() {
            policy.approve(&self.grant);
        }
        // First, so that they make room for others.
        for (name, value) in self.settings.iter().chain(&self.secrets) {
            if value.is_none() {
                match policy.remove_setting(name) {
                    // So that a change can be sent again.
                    Ok(()) | Err(PolicyError::NoSetting(_)) => {}
                    Err(problem) => return Err(problem),
                }
            }
        }
        for (name, value) in &self.settings {
            if let Some(value) = value {
                policy.set_plain(name, value)?;
            }
        }
        for (name, value) in &self.secrets {
            if let Some(value) = value {
                policy.set_secret(name, value, key)?;
            }
        }
        Ok(())
    }
}

fn capabilities(field: &str, value: &Value) -> Result<BTreeSet<Capability>, String> {
    let list = value.as_array();
    let list = list.ok_or_else(|| format!("`{field}` must be a list of capabilities"))?;
    let list = list.iter().enumerate().map(|(index, capability)| {
        let capability = capability.as_str().and_then(Capability::parse);
        capability
            .ok_or_else(|| format!("`{field}[{index}]` is no capability, such as `@neocloud/http`"))
    });
    list.collect()
}

fn values(field: &str, value: &Value) -> Result<BTreeMap<String, Option<String>>, String> {
    let wrong = || format!("`{field}` must be an object with texts, or `null` to remove one");
    let values = value.as_object().ok_or_else(wrong)?.iter();
    let values = values.map(|(name, value)| match value {
        Value::Null => Ok((name.clone(), None)),
        Value::String(value) => Ok((name.clone(), Some(value.clone()))),
        _ => Err(wrong()),
    });
    values.collect()
}

pub fn view(report: &Report) -> Value {
    let names = |capabilities: &BTreeSet<Capability>| {
        let names = capabilities.iter().map(Capability::to_string);
        names.collect::<Vec<_>>()
    };
    let granted = report.requested.difference(&report.unmet);
    let granted = granted.chain(&report.unused).copied().collect();
    let settings = report.settings.iter().map(|(name, kind)| {
        let kind = match kind {
            SettingKind::Plain => "plain",
            SettingKind::Secret => "secret",
        };
        (name.clone(), kind)
    });
    json!({
        "requested": names(&report.requested),
        "granted": names(&granted),
        "unmet": names(&report.unmet),
        "unused": names(&report.unused),
        "settings": settings.collect::<BTreeMap<_, _>>(),
        "pending": report.is_pending,
    })
}

#[cfg(test)]
mod tests {
    use crate::app::Name;

    use super::*;

    #[test]
    fn an_error_never_repeats_what_was_sent() {
        for body in [
            "pears",
            r#"["pears"]"#,
            r#"{ "pears": 1 }"#,
            r#"{ "grant": "pears" }"#,
            r#"{ "grant": ["pears"] }"#,
            r#"{ "withdraw": [{ "pears": 1 }] }"#,
            r#"{ "settings": "pears" }"#,
            r#"{ "settings": { "A": ["pears"] } }"#,
            r#"{ "secrets": { "A": { "pears": 1 } } }"#,
            r#"{ "secrets": { "A": "pears" "#,
            r#"{ "settings": { "A": null }, "secrets": { "A": "pears" } }"#,
            r#"{ "grant": ["legacy"], "withdraw": ["legacy"], "secrets": { "A": "pears" } }"#,
        ] {
            let problem = AccessChange::parse(body.as_bytes()).err();
            let problem = problem.unwrap_or_else(|| panic!("{body} is taken"));
            assert!(!problem.contains("pears"), "{problem}");
        }
    }

    #[test]
    fn what_no_policy_can_take_is_found_without_one() {
        let check = |settings: Value, secrets: Value| {
            let body = json!({ "settings": settings, "secrets": secrets }).to_string();
            AccessChange::parse(body.as_bytes()).unwrap().check()
        };
        let many = |prefix: &str, count: usize, value: Value| {
            let values = (0..count).map(|number| (format!("{prefix}{number}"), value.clone()));
            Value::Object(values.collect())
        };
        // In bytes, not in characters.
        let longest = "ü".repeat(LONGEST_VAR / 2);
        let too_long = format!("{longest}a");
        assert_eq!(
            check(json!({ "A": longest }), json!({ "B": longest })),
            Ok(())
        );
        let expected = Err(PolicyError::TooLong("A".to_owned()));
        assert_eq!(check(json!({ "A": too_long }), json!({})), expected);
        assert_eq!(check(json!({}), json!({ "A": too_long })), expected);
        for value in [json!("a"), Value::Null] {
            let invalid = check(json!({ "A-B": value }), json!({}));
            assert_eq!(invalid, Err(PolicyError::InvalidName));
            // Settings and secrets count together.
            let half = many("A", MOST_VARS / 2, value.clone());
            let rest = MOST_VARS - MOST_VARS / 2;
            let most = check(half.clone(), many("B", rest, value.clone()));
            assert_eq!(most, Ok(()));
            let more = check(half, many("B", rest + 1, value));
            assert_eq!(more, Err(PolicyError::TooMany));
        }
        let all_replaced = check(
            many("OLD", MOST_VARS, Value::Null),
            many("NEW", MOST_VARS, json!("a")),
        );
        assert_eq!(all_replaced, Ok(()));
    }

    #[test]
    fn a_change_can_be_sent_again_and_nothing_decides_nothing() {
        let mut policy = Policy::new(Name::new("shop").unwrap());
        let mut apply = |body: &str| {
            let change = AccessChange::parse(body.as_bytes()).unwrap();
            change.apply(&mut policy, None).unwrap();
            policy.revision()
        };
        assert_eq!(apply("{}"), 0);
        assert_eq!(apply(r#"{ "grant": [], "withdraw": [] }"#), 0);
        let change = r#"{ "grant": ["@neocloud/kv"], "settings": { "A": "1", "B": null } }"#;
        assert_eq!(apply(change), apply(change));
    }
}
