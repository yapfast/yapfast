//! Discord server onboarding prompts and membership verification (rules
//! screening): see <https://docs.discord.food/resources/guild#guild-onboarding-object>
//! and <https://docs.discord.food/resources/guild#member-verification-object>.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::forum::Emoji;

/// Guild member flag: this account finished the server's onboarding flow.
pub const COMPLETED_ONBOARDING: u64 = 1 << 1;
/// Guild member flag: this account bypasses the server's membership gate.
pub const BYPASSES_VERIFICATION: u64 = 1 << 2;
/// Guild member flag: this account started the server's onboarding flow.
pub const STARTED_ONBOARDING: u64 = 1 << 3;

/// A server's onboarding configuration, from `GET /guilds/{id}/onboarding`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Onboarding {
    pub enabled: bool,
    pub default_channel_ids: Vec<String>,
    pub prompts: Vec<Prompt>,
    /// Option ids this account already chose, when Discord includes them.
    pub responses: Vec<String>,
}

/// One onboarding question presented to members.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    pub id: String,
    pub title: String,
    pub single_select: bool,
    pub required: bool,
    pub in_onboarding: bool,
    pub options: Vec<PromptOption>,
}

/// One selectable answer to an onboarding [`Prompt`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptOption {
    pub id: String,
    pub title: String,
    pub description: String,
    pub emoji: Option<Emoji>,
    pub role_ids: Vec<String>,
    pub channel_ids: Vec<String>,
}

/// A server's membership verification form, from
/// `GET /guilds/{id}/member-verification`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerificationForm {
    pub version: Option<String>,
    pub description: Option<String>,
    pub fields: Vec<VerificationField>,
}

/// One field of a membership verification form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationField {
    pub kind: VerificationKind,
    pub label: String,
    pub required: bool,
    /// Rule strings for `TERMS` fields.
    pub values: Vec<String>,
    /// Choices for `MULTIPLE_CHOICE` fields.
    pub choices: Vec<String>,
    pub response: Option<VerificationResponse>,
}

/// The kinds of field Discord's membership verification form carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationKind {
    Terms,
    TextInput,
    Paragraph,
    MultipleChoice,
    Other(String),
}

impl VerificationKind {
    fn parse(kind: &str) -> Self {
        match kind {
            "TERMS" => Self::Terms,
            "TEXT_INPUT" => Self::TextInput,
            "PARAGRAPH" => Self::Paragraph,
            "MULTIPLE_CHOICE" => Self::MultipleChoice,
            other => Self::Other(other.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Terms => "TERMS",
            Self::TextInput => "TEXT_INPUT",
            Self::Paragraph => "PARAGRAPH",
            Self::MultipleChoice => "MULTIPLE_CHOICE",
            Self::Other(other) => other.as_str(),
        }
    }
}

/// The answer submitted for a [`VerificationField`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationResponse {
    Terms(bool),
    Text(String),
    Choice(usize),
}

impl Onboarding {
    /// Reads the onboarding object from `GET /guilds/{id}/onboarding`.
    pub fn parse(value: &Value) -> Self {
        let enabled = value["enabled"].as_bool().unwrap_or(false);
        let default_channel_ids = strings(&value["default_channel_ids"]);
        let responses = strings(&value["responses"]);
        let prompts = value["prompts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_prompt)
            .collect();
        Self {
            enabled,
            default_channel_ids,
            prompts,
            responses,
        }
    }
}

fn parse_prompt(value: &Value) -> Option<Prompt> {
    let id = value["id"].as_str()?.to_owned();
    let title = value["title"].as_str().unwrap_or_default().to_owned();
    let options = value["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(parse_option)
        .collect();
    Some(Prompt {
        id,
        title,
        single_select: value["single_select"].as_bool().unwrap_or(false),
        required: value["required"].as_bool().unwrap_or(false),
        in_onboarding: value["in_onboarding"].as_bool().unwrap_or(true),
        options,
    })
}

fn parse_option(value: &Value) -> Option<PromptOption> {
    let id = value["id"].as_str()?.to_owned();
    let title = value["title"].as_str().unwrap_or_default().to_owned();
    let description = value["description"].as_str().unwrap_or_default().to_owned();
    let emoji = parse_option_emoji(value);
    Some(PromptOption {
        id,
        title,
        description,
        emoji,
        role_ids: strings(&value["role_ids"]),
        channel_ids: strings(&value["channel_ids"]),
    })
}

fn parse_option_emoji(value: &Value) -> Option<Emoji> {
    let id = value["emoji_id"]
        .as_str()
        .or_else(|| value["emoji"]["id"].as_str())
        .filter(|id| !id.is_empty());
    let name = value["emoji_name"]
        .as_str()
        .or_else(|| value["emoji"]["name"].as_str())
        .filter(|name| !name.is_empty());
    match (id, name) {
        (Some(id), name) => Some(Emoji::Custom {
            id: id.to_owned(),
            name: name.unwrap_or_default().to_owned(),
        }),
        (None, Some(name)) => Some(Emoji::Unicode(name.to_owned())),
        (None, None) => None,
    }
}

impl VerificationForm {
    /// Reads the form from `GET /guilds/{id}/member-verification`.
    pub fn parse(value: &Value) -> Self {
        let version = value["version"].as_str().map(str::to_owned);
        let description = value["description"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned);
        let fields = value["form_fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_field)
            .collect();
        Self {
            version,
            description,
            fields,
        }
    }
}

fn parse_field(value: &Value) -> Option<VerificationField> {
    let kind = VerificationKind::parse(value["field_type"].as_str()?);
    let label = value["label"].as_str().unwrap_or_default().to_owned();
    let required = value["required"].as_bool().unwrap_or(true);
    let values = strings(&value["values"]);
    let choices = strings(&value["choices"]);
    let response = match &kind {
        VerificationKind::Terms => value["response"].as_bool().map(VerificationResponse::Terms),
        VerificationKind::TextInput | VerificationKind::Paragraph => value["response"]
            .as_str()
            .map(|text| VerificationResponse::Text(text.to_owned())),
        VerificationKind::MultipleChoice => value["response"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(VerificationResponse::Choice),
        VerificationKind::Other(_) => None,
    };
    Some(VerificationField {
        kind,
        label,
        required,
        values,
        choices,
        response,
    })
}

/// Request body for `POST` / `PUT /guilds/{id}/onboarding-responses`.
pub fn responses_body(
    responses: &[String],
    prompts_seen: &HashMap<String, u64>,
    responses_seen: &HashMap<String, u64>,
) -> Value {
    json!({
        "onboarding_responses": responses,
        "onboarding_prompts_seen": prompts_seen,
        "onboarding_responses_seen": responses_seen,
    })
}

/// Request body for `PUT /guilds/{id}/requests/@me`.
pub fn verification_body(version: Option<&str>, fields: &[VerificationField]) -> Value {
    let form_fields: Vec<Value> = fields
        .iter()
        .map(|field| {
            let mut object = serde_json::Map::new();
            object.insert("field_type".into(), json!(field.kind.as_str()));
            object.insert("label".into(), json!(field.label));
            object.insert("required".into(), json!(field.required));
            if !field.values.is_empty() {
                object.insert("values".into(), json!(field.values));
            }
            if !field.choices.is_empty() {
                object.insert("choices".into(), json!(field.choices));
            }
            if let Some(response) = &field.response {
                let value = match response {
                    VerificationResponse::Terms(agreed) => json!(agreed),
                    VerificationResponse::Text(text) => json!(text),
                    VerificationResponse::Choice(index) => json!(index),
                };
                object.insert("response".into(), value);
            }
            Value::Object(object)
        })
        .collect();
    let mut body = serde_json::Map::new();
    if let Some(version) = version {
        body.insert("version".into(), json!(version));
    }
    body.insert("form_fields".into(), Value::Array(form_fields));
    Value::Object(body)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_onboarding_prompts_and_options_with_either_emoji_shape() {
        let onboarding = Onboarding::parse(&json!({
            "enabled": true,
            "default_channel_ids": ["11"],
            "prompts": [{
                "id": "100",
                "title": "Which system do you use?",
                "single_select": false,
                "required": false,
                "in_onboarding": true,
                "options": [
                    {
                        "id": "201",
                        "title": "Windows",
                        "description": "",
                        "emoji": {"id": null, "name": "🪟"},
                        "role_ids": ["301"],
                        "channel_ids": ["401"]
                    },
                    {
                        "id": "202",
                        "title": "Linux",
                        "description": "Penguin power",
                        "emoji_id": "555",
                        "emoji_name": "tux",
                        "role_ids": ["302"],
                        "channel_ids": []
                    }
                ]
            }]
        }));
        assert!(onboarding.enabled);
        assert_eq!(onboarding.default_channel_ids, ["11"]);
        assert_eq!(onboarding.prompts.len(), 1);
        let prompt = &onboarding.prompts[0];
        assert_eq!(prompt.title, "Which system do you use?");
        assert!(!prompt.single_select && !prompt.required && prompt.in_onboarding);
        assert_eq!(prompt.options[0].emoji, Some(Emoji::Unicode("🪟".into())));
        assert_eq!(
            prompt.options[1].emoji,
            Some(Emoji::Custom {
                id: "555".into(),
                name: "tux".into(),
            })
        );
        assert_eq!(prompt.options[1].description, "Penguin power");
    }

    #[test]
    fn builds_onboarding_and_verification_payloads() {
        let seen_prompts = HashMap::from([("100".to_owned(), 1_700_000_000_000)]);
        let seen_options = HashMap::from([("201".to_owned(), 1_700_000_000_000)]);
        let body = responses_body(&["201".into()], &seen_prompts, &seen_options);
        assert_eq!(body["onboarding_responses"], json!(["201"]));
        assert_eq!(body["onboarding_prompts_seen"]["100"], 1_700_000_000_000u64);

        let form = VerificationForm::parse(&json!({
            "version": "2026-01-01T00:00:00.000000+00:00",
            "description": "Welcome to Test",
            "form_fields": [
                {
                    "field_type": "TERMS",
                    "label": "Read and agree to the server rules",
                    "required": true,
                    "values": ["Be kind", "No spam"]
                },
                {
                    "field_type": "TEXT_INPUT",
                    "label": "How did you find us?",
                    "required": false
                }
            ]
        }));
        assert_eq!(form.fields.len(), 2);
        let mut answered = form.fields.clone();
        answered[0].response = Some(VerificationResponse::Terms(true));
        answered[1].response = Some(VerificationResponse::Text("GitHub".into()));
        let submit = verification_body(form.version.as_deref(), &answered);
        assert_eq!(submit["version"], "2026-01-01T00:00:00.000000+00:00");
        assert_eq!(submit["form_fields"][0]["response"], true);
        assert_eq!(submit["form_fields"][1]["response"], "GitHub");
    }
}
