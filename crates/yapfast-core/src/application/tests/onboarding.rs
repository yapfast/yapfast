use super::*;
use crate::chat::{
    DiscordCommand, OnboardingData, OnboardingOption, OnboardingPrompt, VerificationAnswer,
    VerificationField, VerificationForm, VerificationKind,
};
use yapfast_discord::{
    marked::{MarkedServer, ServerMarks},
    ready::{Channel, Server},
    service::{Snapshot, Status},
};

fn onboarding_server(onboarding_needed: bool, pending: bool) -> Application {
    let mut app = Application::default();
    let server = Server {
        id: "10".into(),
        name: "Yapfast".into(),
        owner_id: Some("99".into()),
        community: true,
        onboarding: true,
        member_verification: pending,
        text_channels: vec![Channel {
            id: "11".into(),
            name: "general".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let marks = ServerMarks {
        onboarding_needed,
        pending,
        ..Default::default()
    };
    app.apply(discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        servers: vec![MarkedServer {
            server: Arc::new(server),
            marks: Arc::new(marks),
        }],
        ..Default::default()
    }));
    app
}

fn sample_data(with_verification: bool) -> OnboardingData {
    OnboardingData {
        prompts: vec![
            OnboardingPrompt {
                id: "p1".into(),
                title: "Which system do you use?".into(),
                single_select: false,
                required: false,
                in_onboarding: true,
                options: vec![
                    OnboardingOption {
                        id: "o1".into(),
                        title: "Windows".into(),
                        ..Default::default()
                    },
                    OnboardingOption {
                        id: "o2".into(),
                        title: "Linux".into(),
                        ..Default::default()
                    },
                ],
            },
            OnboardingPrompt {
                id: "p2".into(),
                title: "Pick a role".into(),
                single_select: true,
                required: true,
                in_onboarding: true,
                options: vec![
                    OnboardingOption {
                        id: "o3".into(),
                        title: "Tester".into(),
                        ..Default::default()
                    },
                    OnboardingOption {
                        id: "o4".into(),
                        title: "Contributor".into(),
                        ..Default::default()
                    },
                ],
            },
        ],
        responses: vec![],
        verification: with_verification.then(|| VerificationForm {
            version: Some("2026-01-01T00:00:00+00:00".into()),
            description: Some("Read the rules".into()),
            fields: vec![VerificationField {
                kind: VerificationKind::Terms,
                label: "Server Rules".into(),
                required: true,
                values: vec!["Be respectful".into()],
                choices: vec![],
                answer: None,
            }],
        }),
    }
}

#[test]
fn navigating_to_a_server_needing_onboarding_opens_the_flow_and_submits() {
    let mut app = onboarding_server(true, true);
    let effects = app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    assert!(matches!(
        effects.iter().find(|e| matches!(e, Effect::Backend(Command::Discord(DiscordCommand::LoadOnboarding { .. })))),
        Some(Effect::Backend(Command::Discord(DiscordCommand::LoadOnboarding {
            server,
            prompts: true,
            verification: true,
        }))) if server == "discord:10"
    ));
    assert!(app.state.onboarding().is_some_and(|s| s.loading));

    app.apply(Event::OnboardingLoaded {
        server: "discord:10".into(),
        result: Ok(sample_data(true)),
    });
    let screen = app.state.onboarding().expect("onboarding open");
    assert!(!screen.loading);
    assert_eq!(screen.total_steps(), 3);
    assert!(screen.can_advance(), "first prompt is optional");

    // Multi-select toggles both options on step 0.
    app.dispatch(Action::ToggleOnboardingOption {
        prompt: "p1".into(),
        option: "o1".into(),
    });
    app.dispatch(Action::ToggleOnboardingOption {
        prompt: "p1".into(),
        option: "o2".into(),
    });
    assert_eq!(
        app.state.onboarding().unwrap().selected_for("p1"),
        ["o1", "o2"]
    );

    // Step 1 is single-select and required.
    app.dispatch(Action::OnboardingNext);
    assert_eq!(app.state.onboarding().unwrap().step, 1);
    assert!(!app.state.onboarding().unwrap().can_advance());
    app.dispatch(Action::ToggleOnboardingOption {
        prompt: "p2".into(),
        option: "o3".into(),
    });
    app.dispatch(Action::ToggleOnboardingOption {
        prompt: "p2".into(),
        option: "o4".into(),
    });
    assert_eq!(
        app.state.onboarding().unwrap().selected_for("p2"),
        ["o4"],
        "single_select replaces previous option"
    );
    assert!(app.state.onboarding().unwrap().can_advance());

    // Step 2 is the membership verification rules form.
    app.dispatch(Action::OnboardingNext);
    let screen = app.state.onboarding().unwrap();
    assert!(screen.on_verification());
    assert!(!screen.can_advance(), "terms must be accepted");

    app.dispatch(Action::SetVerificationTerms {
        index: 0,
        agreed: true,
    });
    assert!(app.state.onboarding().unwrap().can_advance());

    let effects = app.dispatch(Action::SubmitOnboarding);
    let submitted = effects.into_iter().find_map(|effect| match effect {
        Effect::Backend(Command::Discord(DiscordCommand::SubmitOnboarding {
            server,
            onboarding,
            verification,
        })) => Some((server, onboarding, verification)),
        _ => None,
    });
    let (server, onboarding, verification) = submitted.expect("submit command");
    assert_eq!(server, "discord:10");
    let onboarding = onboarding.expect("onboarding responses");
    assert_eq!(onboarding.responses, ["o1", "o2", "o4"]);
    assert!(!onboarding.update);
    let verification = verification.expect("verification form");
    assert_eq!(
        verification.fields[0].answer,
        Some(VerificationAnswer::Terms(true))
    );

    app.apply(Event::OnboardingSubmitted {
        server: "discord:10".into(),
        result: Ok(()),
    });
    assert!(app.state.onboarding().is_none());
}

#[test]
fn dismissing_onboarding_keeps_banner_and_allows_reopening() {
    let mut app = onboarding_server(true, false);
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    assert!(app.state.onboarding().is_some());

    app.dispatch(Action::DismissOnboarding);
    assert!(app.state.onboarding().is_none());
    assert!(
        app.state.pending_server_onboarding().is_some(),
        "banner stays visible while onboarding is unfinished"
    );

    // Navigating away and back doesn't force it open again in the same session.
    app.dispatch(Action::Navigate(Navigation::DirectMessages));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    assert!(app.state.onboarding().is_none());

    // Clicking Start on the banner opens it again.
    let effects = app.dispatch(Action::OpenOnboarding {
        server: "discord:10".into(),
        edit_prompts: false,
    });
    assert!(!effects.is_empty());
    assert!(app.state.onboarding().is_some());
}

#[test]
fn editing_completed_onboarding_uses_put_and_keeps_all_prompts() {
    let mut app = onboarding_server(false, false);
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    assert!(app.state.onboarding().is_none());

    app.dispatch(Action::OpenOnboarding {
        server: "discord:10".into(),
        edit_prompts: true,
    });
    let mut data = sample_data(false);
    data.prompts[0].in_onboarding = false;
    data.responses = vec!["o2".into()];
    app.apply(Event::OnboardingLoaded {
        server: "discord:10".into(),
        result: Ok(data),
    });
    let screen = app.state.onboarding().expect("editing open");
    assert!(screen.editing);
    assert_eq!(
        screen.prompts.len(),
        2,
        "editing shows non-onboarding prompts too"
    );
    assert_eq!(screen.selected_for("p1"), ["o2"]);
}

#[test]
fn nothing_to_ask_does_not_load_again() {
    let mut app = onboarding_server(true, false);
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let mut data = sample_data(false);
    for prompt in &mut data.prompts {
        prompt.in_onboarding = false;
    }
    app.apply(Event::OnboardingLoaded {
        server: "discord:10".into(),
        result: Ok(data),
    });
    assert!(app.state.onboarding().is_none());

    app.dispatch(Action::Navigate(Navigation::DirectMessages));
    let effects = app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    assert!(
        !effects.iter().any(|effect| matches!(
            effect,
            Effect::Backend(Command::Discord(DiscordCommand::LoadOnboarding { .. }))
        )),
        "loads once"
    );
}
