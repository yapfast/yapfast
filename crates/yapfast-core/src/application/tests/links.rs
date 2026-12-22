//! Links Yapfast opens itself: invites, events, gifts and authorizations.

use super::*;

#[test]
#[cfg(feature = "discord")]
fn discord_links_yapfast_cant_show_are_left_to_the_browser() {
    use discord::DiscordRoute;
    let channel = |guild: &str, channel: &str| DiscordRoute::Channel {
        guild: guild.into(),
        channel: channel.into(),
    };
    let user = DiscordRoute::User {
        user: "4242".into(),
    };
    let event = |guild: &str| DiscordRoute::Event {
        guild: guild.into(),
        event: "12".into(),
    };
    let mut app = discord_server();
    let state = &app.state;
    assert!(state.opens_discord_route(&DiscordRoute::Server { guild: "10".into() }));
    assert!(state.opens_discord_route(&channel("10", "11")));
    assert!(
        state.opens_discord_route(&channel("10", "77")),
        "a thread, which opening asks for"
    );
    assert!(state.opens_discord_route(&user));
    assert!(state.opens_discord_route(&event("10")));
    assert!(
        !state.opens_discord_route(&DiscordRoute::Server { guild: "50".into() }),
        "a server the account isn't in"
    );
    assert!(!state.opens_discord_route(&event("50")));
    assert!(!state.opens_discord_route(&channel("50", "51")));
    assert!(
        !state.opens_discord_route(&channel("@me", "77")),
        "an unknown DM"
    );

    app.state.discord_online = false;
    let state = &app.state;
    assert!(state.opens_discord_route(&channel("10", "11")), "listed");
    assert!(!state.opens_discord_route(&channel("10", "77")));
    assert!(!state.opens_discord_route(&user));
    assert!(!state.opens_discord_route(&DiscordRoute::Invite { code: "abc".into() }));
    assert!(
        !state.opens_discord_route(&event("10")),
        "the server is listed, but the event can't be looked up"
    );
}

#[cfg(feature = "discord")]
fn invite_to(code: &str, guild: &str, channel: &str) -> chat::InvitePreview {
    chat::InvitePreview {
        code: code.into(),
        server: format!("discord:{guild}"),
        name: "Builders".into(),
        icon: None,
        room: format!("discord:{guild}:{channel}"),
        channel: "general".into(),
        channel_type: 0,
        voice: false,
        members: Some(42),
        online: Some(7),
    }
}

#[test]
#[cfg(feature = "discord")]
fn join_a_server_shows_the_invite_and_joins_on_the_click() {
    let mut app = discord_server();
    app.dispatch(Action::OpenJoinServer);
    assert!(
        app.dispatch(Action::FindInvite("two words".into()))
            .is_empty()
    );
    assert!(app.state.join.as_ref().unwrap().error.is_some());

    let effects = app.dispatch(Action::FindInvite(" https://discord.gg/abc ".into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ResolveInvite { code, typed: Some(typed) }))]
            if code == "abc" && typed == " https://discord.gg/abc "
    ));
    let join = app.state.join.clone().unwrap();
    assert!(join.resolving && join.error.is_none());
    // An answer about another invite, typed before, changes nothing.
    app.apply(Event::InviteResolved {
        code: "old".into(),
        result: Ok(invite_to("old", "30", "31")),
    });
    assert!(app.state.join.as_ref().unwrap().preview.is_none());
    app.apply(Event::InviteResolved {
        code: "abc".into(),
        result: Ok(invite_to("abc", "20", "21")),
    });
    let join = app.state.join.clone().unwrap();
    assert!(!join.resolving && !join.member);
    assert_eq!(join.preview.unwrap().name, "Builders");

    let effects = app.dispatch(Action::JoinServer);
    assert!(matches!(
        effects.as_slice(),
        [Effect::OpenPage(page)] if page == "https://discord.gg/abc"
    ));
    assert!(app.state.join.is_none());

    // Once Discord lists the server, the pending open takes effect.
    let mut snapshot = yapfast_discord::service::Snapshot::clone(app.discord.as_ref().unwrap());
    let joined = yapfast_discord::ready::server(&serde_json::json!({
        "id": "20", "owner_id": "99",
        "properties": {"name": "Builders"},
        "roles": [{"id": "20", "name": "@everyone", "position": 0,
                   "permissions": yapfast_discord::ready::permission::VIEW_CHANNEL.to_string()}],
        "channels": [{"id": "21", "type": 0, "name": "general", "position": 0}],
    }))
    .unwrap();
    snapshot.servers.push(MarkedServer::from(joined));
    app.apply(discord_event(snapshot));
    assert_eq!(app.state.selected.as_deref(), Some("discord:20:21"));
    assert_eq!(
        app.state.navigation,
        Navigation::Server("discord:20".into())
    );
}

#[test]
#[cfg(feature = "discord")]
fn an_invite_link_opens_the_server_or_the_dialog() {
    let mut app = discord_server();
    // A link to a server she's in goes straight there.
    let effects = app.dispatch(Action::OpenInviteLink("in".into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::ResolveInvite { typed: None, .. }
        ))]
    ));
    app.apply(Event::InviteResolved {
        code: "in".into(),
        result: Ok(invite_to("in", "10", "13")),
    });
    assert!(app.state.join.is_none());
    assert_eq!(app.state.selected.as_deref(), Some("discord:10:13"));

    // One she isn't in shows it, and Join opens the browser to accept it.
    app.dispatch(Action::OpenInviteLink("new".into()));
    app.apply(Event::InviteResolved {
        code: "new".into(),
        result: Ok(invite_to("new", "30", "31")),
    });
    let effects = app.dispatch(Action::JoinServer);
    assert!(matches!(
        effects.as_slice(),
        [Effect::OpenPage(page)] if page == "https://discord.gg/new"
    ));
    assert!(app.state.join.is_none());
}

#[test]
#[cfg(feature = "discord")]
fn an_unknown_invite_says_so() {
    let mut app = discord_server();
    app.dispatch(Action::OpenJoinServer);
    app.dispatch(Action::FindInvite("gone".into()));
    app.apply(Event::InviteResolved {
        code: "gone".into(),
        result: Err("This invite is invalid or has expired.".into()),
    });
    let join = app.state.join.clone().unwrap();
    assert!(join.preview.is_none() && !join.resolving);
    assert_eq!(
        join.error.as_deref(),
        Some("This invite is invalid or has expired.")
    );
}

#[test]
#[cfg(feature = "discord")]
fn server_discovery_loads_filters_paginates_and_opens_servers() {
    let mut app = discord_server();
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    assert_eq!(
        app.state.navigation,
        Navigation::Server("discord:10".into())
    );
    let effects = app.dispatch(Action::OpenDiscover);
    assert_eq!(app.state.navigation, Navigation::DirectMessages);
    assert_eq!(app.state.dm_screen, Some(DmScreen::Discover));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::DiscoverServers {
            category: None,
            query,
            offset: 0,
        })) if query.is_empty()
    )));

    app.apply(Event::DiscoverLoaded {
        category: None,
        query: String::new(),
        offset: 0,
        result: Ok(chat::DiscoveryPage {
            total: 2,
            guilds: vec![chat::DiscoverableServer {
                id: "500".into(),
                name: "Rust Hub".into(),
                description: "Systems chat".into(),
                vanity_url: Some("rusthub".into()),
                members: 1200,
                online: 300,
                verified: true,
                ..Default::default()
            }],
        }),
    });
    let discover = app.state.discover.as_ref().unwrap();
    assert!(!discover.loading);
    assert_eq!(discover.guilds.len(), 1);
    assert_eq!(discover.total, 2);

    // Typed but not searched, the field leaves Load more on the shown
    // results' query.
    app.dispatch(Action::DiscoverQuery("chess".into()));
    assert!(matches!(
        app.dispatch(Action::DiscoverMore).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::DiscoverServers {
            category: None,
            query,
            offset: 1,
        }))] if query.is_empty()
    ));
    app.apply(Event::DiscoverLoaded {
        category: None,
        query: String::new(),
        offset: 1,
        result: Ok(chat::DiscoveryPage {
            total: 2,
            guilds: vec![chat::DiscoverableServer {
                id: "501".into(),
                name: "Go Hub".into(),
                ..Default::default()
            }],
        }),
    });
    let discover = app.state.discover.as_ref().unwrap();
    assert!(!discover.loading);
    assert_eq!(discover.guilds.len(), 2);
    // Submitted, it searches from the top.
    assert!(matches!(
        app.dispatch(Action::DiscoverSearch).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::DiscoverServers {
            query,
            offset: 0,
            ..
        }))] if query == "chess"
    ));
    app.apply(Event::DiscoverLoaded {
        category: None,
        query: "chess".into(),
        offset: 0,
        result: Ok(chat::DiscoveryPage {
            total: 1,
            guilds: vec![chat::DiscoverableServer {
                id: "500".into(),
                name: "Rust Hub".into(),
                vanity_url: Some("rusthub".into()),
                ..Default::default()
            }],
        }),
    });

    // Clicking Join opens the vanity invite in browser.
    assert!(matches!(
        app.dispatch(Action::OpenDiscoveredServer("500".into())).as_slice(),
        [Effect::OpenPage(url)] if url == "https://discord.gg/rusthub"
    ));

    // Switching category dispatches a filtered fetch.
    assert!(matches!(
        app.dispatch(Action::DiscoverCategory(1)).as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::DiscoverServers {
                category: Some(1),
                offset: 0,
                ..
            }
        ))]
    ));
}

#[test]
#[cfg(feature = "discord")]
fn creating_a_server_validates_name_reads_icon_and_dispatches_create() {
    let mut app = discord_server();
    // An empty name without one, as Discord's client suggests.
    app.dispatch(Action::OpenCreateServer);
    assert_eq!(app.state.create_server.as_ref().unwrap().name, "");
    // The Discord account's name, not the one Matrix may show.
    app.state.account_name = Some("Matrix Alice".into());
    app.state.discord_active = "1".into();
    app.state.discord_accounts = vec![chat::DiscordAccount {
        needs_login: false,
        id: "1".into(),
        username: "alice".into(),
        name: "Alice".into(),
        avatar: None,
    }];
    app.dispatch(Action::OpenCreateServer);
    let dialog = app.state.create_server.as_ref().unwrap();
    assert_eq!(dialog.name, "Alice's server");
    assert!(app.state.join.is_none());

    // Name shorter than 2 chars shows an inline error.
    app.dispatch(Action::CreateServerName("a".into()));
    assert!(app.dispatch(Action::CreateServer).is_empty());
    assert!(app.state.create_server.as_ref().unwrap().error.is_some());

    // Picking an icon reads it off-thread; CreateServer dispatches once ready.
    app.dispatch(Action::CreateServerName("My New Guild".into()));
    let icon_path = std::path::PathBuf::from("icon.png");
    assert!(matches!(
        app.dispatch(Action::CreateServerIcon(Some(icon_path.clone()))).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ReadServerCreateIcon(p)))]
            if *p == icon_path
    ));
    assert!(app.state.create_server.as_ref().unwrap().reading_icon);
    let picked = chat::PickedPicture {
        mime: "image/png",
        data: vec![1, 2, 3].into(),
        preview: Arc::new(chat::Picture {
            width: 1,
            height: 1,
            rgba: chat::Pixels::new(1, 1, vec![0; 4]),
            animation: None,
        }),
    };
    app.apply(Event::ServerCreateIconRead(Ok(picked)));
    assert!(matches!(
        app.dispatch(Action::CreateServer).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::CreateServer { name, icon: Some(_) }))]
            if name == "My New Guild"
    ));
    assert!(app.state.create_server.as_ref().unwrap().creating);
    app.apply(Event::ServerCreated(Ok("999".into())));
    assert!(app.state.create_server.is_none());

    // The new server opens once Discord's GUILD_CREATE lists it.
    assert_ne!(
        app.state.navigation,
        Navigation::Server("discord:999".into())
    );
    let mut snapshot = yapfast_discord::service::Snapshot::clone(app.discord.as_ref().unwrap());
    let made = yapfast_discord::ready::server(&serde_json::json!({
        "id": "999", "owner_id": "1",
        "properties": {"name": "My New Guild"},
        "roles": [{"id": "999", "name": "@everyone", "position": 0,
                   "permissions": yapfast_discord::ready::permission::VIEW_CHANNEL.to_string()}],
        "channels": [{"id": "1000", "type": 0, "name": "general", "position": 0}],
    }))
    .unwrap();
    snapshot.servers.push(MarkedServer::from(made));
    app.apply(discord_event(snapshot));
    assert_eq!(
        app.state.navigation,
        Navigation::Server("discord:999".into())
    );
}

#[test]
#[cfg(feature = "discord")]
fn inline_invite_cards_extract_deduplicate_cache_and_join() {
    assert_eq!(
        discord::invite_codes(
            "Join https://discord.gg/abc123 and `https://discord.gg/code` or <https://discord.gg/suppressed> and https://discord.com/invite/xyz789 plus https://discord.gg/abc123!"
        ),
        vec![
            "abc123".to_owned(),
            "suppressed".to_owned(),
            "xyz789".to_owned()
        ]
    );

    let mut app = discord_server();
    // First resolution dispatches ResolveInvite; second is deduplicated.
    assert!(matches!(
        app.dispatch(Action::ResolveInlineInvite("abc123".into())).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ResolveInvite { code, typed: None }))]
            if code == "abc123"
    ));
    assert!(
        app.dispatch(Action::ResolveInlineInvite("abc123".into()))
            .is_empty()
    );
    assert_eq!(
        app.state.inline_invites.get("abc123"),
        Some(&InlineInvite::Loading)
    );

    // Resolving caches the preview without opening JoinDialog.
    let preview = invite_to("abc123", "99", "999");
    app.apply(Event::InviteResolved {
        code: "abc123".into(),
        result: Ok(preview.clone()),
    });
    assert!(app.state.join.is_none());
    assert_eq!(
        app.state.inline_invites.get("abc123"),
        Some(&InlineInvite::Valid(preview))
    );

    // Accepting a non-member invite opens the browser invite page.
    assert!(matches!(
        app.dispatch(Action::AcceptInlineInvite("abc123".into())).as_slice(),
        [Effect::OpenPage(url)] if url == "https://discord.gg/abc123"
    ));

    // Invalid invite caches as Invalid.
    app.dispatch(Action::ResolveInlineInvite("dead".into()));
    app.apply(Event::InviteResolved {
        code: "dead".into(),
        result: Err("expired".into()),
    });
    assert_eq!(
        app.state.inline_invites.get("dead"),
        Some(&InlineInvite::Invalid)
    );

    // A friend's invite gets no card, rather than an Invalid Invite one.
    app.dispatch(Action::ResolveInlineInvite("friend".into()));
    app.apply(Event::InviteResolved {
        code: "friend".into(),
        result: Err(yapfast_discord::invite::NOT_A_SERVER.into()),
    });
    assert_eq!(
        app.state.inline_invites.get("friend"),
        Some(&InlineInvite::NotAServer)
    );
}

#[test]
#[cfg(feature = "discord")]
fn invite_links_are_found_as_discords_client_finds_them() {
    let codes = |body: &str| discord::invite_codes(body);
    // Without https:// at a word's start, but not glued to other text.
    assert_eq!(codes("discord.gg/bare"), ["bare"]);
    assert_eq!(codes("see discord.com/invite/web."), ["web"]);
    assert!(codes("xdiscord.gg/glued").is_empty());
    // Ended by brackets and quotes, trailing punctuation left off.
    assert_eq!(codes("[here](https://discord.gg/masked)"), ["masked"]);
    assert_eq!(
        codes("(https://discord.gg/paren), \"https://discord.gg/q\"?"),
        ["paren", "q"]
    );
    // Code blocks and spans, but not a lone backtick.
    assert!(codes("```\nhttps://discord.gg/fenced\n```").is_empty());
    assert!(codes("``https://discord.gg/double``").is_empty());
    assert!(codes("```https://discord.gg/unclosed").is_empty());
    assert_eq!(codes("it` https://discord.gg/after"), ["after"]);
    // Ten at most.
    let many: Vec<String> = (0..12)
        .map(|n| format!("https://discord.gg/c{n}"))
        .collect();
    assert_eq!(codes(&many.join(" ")).len(), 10);
    assert!(codes("https://example.com/invite/nope").is_empty());
}

#[test]
#[cfg(feature = "discord")]
fn an_event_link_shows_the_event_and_marks_interest_on_the_click() {
    let event = |interested: bool, over: bool| chat::EventPreview {
        event: "11".into(),
        guild: "10".into(),
        name: "Alien meetup".into(),
        description: Some("Aliens only!".into()),
        starts_at: 1_800_000_000,
        ends_at: None,
        room: Some("discord:10:13".into()),
        location: None,
        kind: chat::EventKind::Voice,
        creator_id: Some("99".into()),
        creator: Some("Dziurwa".into()),
        interested_count: Some(7),
        image: None,
        active: false,
        over,
        interested,
    };
    let mut app = discord_server();
    let effects = app.dispatch(Action::OpenEventLink {
        guild: "10".into(),
        event: "11".into(),
    });
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ResolveEvent { guild, event }))]
            if guild == "10" && event == "11"
    ));
    assert!(app.state.scheduled_event.as_ref().unwrap().resolving);
    // Interest changes only from the click, once the event shows.
    assert!(app.dispatch(Action::ToggleEventInterest).is_empty());
    app.apply(Event::EventResolved {
        event: "other".into(),
        result: Ok(event(false, false)),
    });
    assert!(
        app.state
            .scheduled_event
            .as_ref()
            .unwrap()
            .preview
            .is_none()
    );
    app.apply(Event::EventResolved {
        event: "11".into(),
        result: Ok(event(false, false)),
    });
    let shown = app.state.scheduled_event.clone().unwrap();
    assert!(!shown.resolving);
    assert_eq!(shown.preview.unwrap().name, "Alien meetup");

    let effects = app.dispatch(Action::ToggleEventInterest);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::SetEventInterest { preview, interested: true }))]
            if preview.event == "11"
    ));
    assert!(
        app.dispatch(Action::ToggleEventInterest).is_empty(),
        "one change at a time"
    );
    app.apply(Event::EventInterestSet {
        event: "11".into(),
        interested: true,
        result: Ok(()),
    });
    let shown = app.state.scheduled_event.clone().unwrap();
    let preview = shown.preview.unwrap();
    assert!(preview.interested && !shown.marking);
    assert_eq!(preview.interested_count, Some(8));

    // And back again, on the next click.
    let effects = app.dispatch(Action::ToggleEventInterest);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::SetEventInterest {
                interested: false,
                ..
            }
        ))]
    ));
    app.apply(Event::EventInterestSet {
        event: "11".into(),
        interested: false,
        result: Ok(()),
    });
    let preview = app.state.scheduled_event.clone().unwrap().preview.unwrap();
    assert!(!preview.interested);
    assert_eq!(preview.interested_count, Some(7));

    // An event that's over offers no change, and Discord's refusal to
    // show one stays in the dialog.
    app.dispatch(Action::OpenEventLink {
        guild: "10".into(),
        event: "11".into(),
    });
    app.apply(Event::EventResolved {
        event: "11".into(),
        result: Ok(event(false, true)),
    });
    assert!(app.dispatch(Action::ToggleEventInterest).is_empty());
    app.dispatch(Action::OpenEventLink {
        guild: "10".into(),
        event: "gone".into(),
    });
    app.apply(Event::EventResolved {
        event: "gone".into(),
        result: Err("Unknown Guild Scheduled Event".into()),
    });
    let shown = app.state.scheduled_event.clone().unwrap();
    assert!(shown.preview.is_none() && !shown.resolving);
    assert_eq!(
        shown.error.as_deref(),
        Some("Unknown Guild Scheduled Event")
    );
}

#[test]
#[cfg(feature = "discord")]
fn a_gift_link_shows_the_gift_and_redeems_on_the_click() {
    let gift = |redeemed: bool, spent: bool| chat::GiftPreview {
        name: "Nitro".into(),
        plan: Some("Nitro Monthly".into()),
        gifter: Some("Gift Giver".into()),
        redeemed,
        spent,
        in_discord: false,
    };
    let code = "2CG6SV9QtRxerJTgCYNDnU7M";
    let mut app = discord_server();
    let effects = app.dispatch(Action::OpenGiftLink(code.into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ResolveGift { code: asked }))]
            if asked == code
    ));
    assert!(app.state.gift.as_ref().unwrap().resolving);
    // Redeeming before the gift shows, or from looking it up, never
    // happens; only the click does it.
    assert!(app.dispatch(Action::RedeemGift).is_empty());
    app.apply(Event::GiftResolved {
        code: "other".into(),
        result: Ok(gift(false, false)),
    });
    assert!(app.state.gift.as_ref().unwrap().preview.is_none());
    app.apply(Event::GiftResolved {
        code: code.into(),
        result: Ok(gift(false, false)),
    });
    let shown = app.state.gift.clone().unwrap();
    assert!(!shown.resolving && !shown.redeemed);
    assert_eq!(shown.preview.unwrap().name, "Nitro");

    let effects = app.dispatch(Action::RedeemGift);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::RedeemGift { code: redeemed, .. }))]
            if redeemed == code
    ));
    assert!(
        app.dispatch(Action::RedeemGift).is_empty(),
        "one redemption at a time"
    );
    app.apply(Event::GiftRedeemed {
        code: code.into(),
        result: Ok(()),
    });
    let shown = app.state.gift.clone().unwrap();
    assert!(shown.redeemed && app.state.redeeming_gifts.is_empty());
    assert!(shown.preview.unwrap().redeemed);
    assert!(app.dispatch(Action::RedeemGift).is_empty(), "and not twice");

    // A gift this account redeemed, or anyone used up, shows but offers
    // nothing to redeem.
    for preview in [gift(true, false), gift(false, true)] {
        app.dispatch(Action::OpenGiftLink(code.into()));
        app.apply(Event::GiftResolved {
            code: code.into(),
            result: Ok(preview),
        });
        assert!(app.dispatch(Action::RedeemGift).is_empty());
    }

    // Discord's refusal stays in the dialog.
    app.dispatch(Action::OpenGiftLink("gone".into()));
    app.apply(Event::GiftResolved {
        code: "gone".into(),
        result: Err("Unknown Gift Code".into()),
    });
    let shown = app.state.gift.clone().unwrap();
    assert!(shown.preview.is_none() && !shown.resolving);
    assert_eq!(shown.error.as_deref(), Some("Unknown Gift Code"));
}

#[test]
#[cfg(feature = "discord")]
fn a_gift_only_discord_can_redeem_opens_in_the_browser() {
    let mut app = discord_server();
    app.dispatch(Action::OpenGiftLink("AbCdEfGhIjKlMnOp".into()));
    app.apply(Event::GiftResolved {
        code: "AbCdEfGhIjKlMnOp".into(),
        result: Ok(chat::GiftPreview {
            name: "Nitro".into(),
            plan: None,
            gifter: None,
            redeemed: false,
            spent: false,
            in_discord: true,
        }),
    });
    assert!(app.dispatch(Action::RedeemGift).is_empty());
    assert!(matches!(
        app.dispatch(Action::OpenGiftInBrowser).as_slice(),
        [Effect::OpenPage(page)] if page == "https://discord.com/gifts/AbCdEfGhIjKlMnOp"
    ));
    assert!(app.state.gift.is_none());
}

#[test]
#[cfg(feature = "discord")]
fn a_gift_closed_while_redeeming_shows_the_answer_when_opened_again() {
    let gift = || chat::GiftPreview {
        name: "Nitro".into(),
        plan: None,
        gifter: None,
        redeemed: false,
        spent: false,
        in_discord: false,
    };
    let code = "2CG6SV9QtRxerJTgCYNDnU7M";
    let mut app = discord_server();
    let open = |app: &mut Application| {
        app.dispatch(Action::OpenGiftLink(code.into()));
        app.apply(Event::GiftResolved {
            code: code.into(),
            result: Ok(gift()),
        });
    };
    open(&mut app);
    assert_eq!(app.dispatch(Action::RedeemGift).len(), 1);
    app.dispatch(Action::CloseGift);

    // Opened again before Discord answers, and looked up before it does:
    // the gift is still redeeming, so it isn't redeemed a second time.
    open(&mut app);
    assert_eq!(app.state.redeeming_gifts, [code]);
    assert!(app.dispatch(Action::RedeemGift).is_empty());
    app.apply(Event::GiftRedeemed {
        code: code.into(),
        result: Ok(()),
    });
    let shown = app.state.gift.clone().unwrap();
    assert!(shown.redeemed && shown.preview.unwrap().redeemed);
    assert!(app.state.redeeming_gifts.is_empty());

    // A refusal reaches the reopened dialog too, and the gift can be
    // tried again.
    open(&mut app);
    app.dispatch(Action::RedeemGift);
    app.dispatch(Action::CloseGift);
    app.dispatch(Action::OpenGiftLink(code.into()));
    app.apply(Event::GiftRedeemed {
        code: code.into(),
        result: Err("Couldn't redeem the gift".into()),
    });
    let shown = app.state.gift.clone().unwrap();
    assert_eq!(shown.error.as_deref(), Some("Couldn't redeem the gift"));
    app.apply(Event::GiftResolved {
        code: code.into(),
        result: Ok(gift()),
    });
    assert_eq!(app.dispatch(Action::RedeemGift).len(), 1);
}

#[test]
#[cfg(feature = "discord")]
fn an_authorization_link_shows_the_app_and_authorizes_on_the_click() {
    let bot_preview = |locked: bool| chat::OAuthPreview {
        query: "client_id=157730590492196864&scope=bot&permissions=2048&guild_id=10".into(),
        name: "Alien App".into(),
        about: Some("Beams messages up.".into()),
        icon: None,
        bot: Some("Alien App".into()),
        wants: vec!["Add a bot to a server"],
        permissions: Some(2048),
        controls_client: false,
        authorized: false,
        redirect: None,
        guild_install: true,
        guild_locked: locked,
        wanted_guild: Some("10".into()),
        guilds: vec![
            chat::OAuthGuild {
                id: "10".into(),
                name: "Server".into(),
                icon: None,
                can_add: true,
            },
            chat::OAuthGuild {
                id: "20".into(),
                name: "Builders".into(),
                icon: None,
                can_add: true,
            },
            chat::OAuthGuild {
                id: "30".into(),
                name: "Elsewhere".into(),
                icon: None,
                can_add: false,
            },
        ],
    };
    let query = "client_id=157730590492196864&scope=bot&permissions=2048&guild_id=10";
    let mut app = discord_server();
    let effects = app.dispatch(Action::OpenOAuthLink(query.into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ResolveOAuth { query: sent }))]
            if sent == query
    ));
    // Authorizing before the app shows, or from looking it up, never
    // happens; only the click does it.
    assert!(app.dispatch(Action::AuthorizeOAuth).is_empty());
    app.apply(Event::OAuthResolved {
        query: query.into(),
        result: Ok(bot_preview(false)),
    });
    let shown = app.state.oauth.clone().unwrap();
    assert!(!shown.resolving);
    assert_eq!(
        shown.guild.as_deref(),
        Some("10"),
        "the link's server first"
    );
    // Another managed server can be picked; one she doesn't manage can't.
    app.dispatch(Action::ChooseOAuthGuild("30".into()));
    assert_eq!(
        app.state.oauth.as_ref().unwrap().guild.as_deref(),
        Some("10")
    );
    app.dispatch(Action::ChooseOAuthGuild("20".into()));
    assert_eq!(
        app.state.oauth.as_ref().unwrap().guild.as_deref(),
        Some("20")
    );

    let effects = app.dispatch(Action::AuthorizeOAuth);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::AuthorizeOAuth { guild: Some(guild), .. }))]
            if guild == "20"
    ));
    assert!(
        app.dispatch(Action::AuthorizeOAuth).is_empty(),
        "once at a time"
    );
    app.apply(Event::OAuthAuthorized {
        query: query.into(),
        result: Ok("https://discord.com/channels/@me".into()),
    });
    let shown = app.state.oauth.clone().unwrap();
    assert!(shown.done && !shown.authorizing);

    // A link that locks its server keeps it, whatever is picked.
    app.dispatch(Action::OpenOAuthLink(query.into()));
    app.apply(Event::OAuthResolved {
        query: query.into(),
        result: Ok(bot_preview(true)),
    });
    app.dispatch(Action::ChooseOAuthGuild("20".into()));
    assert_eq!(
        app.state.oauth.as_ref().unwrap().guild.as_deref(),
        Some("10")
    );

    // A sign-in flow sends her on to the app's own address, with its code.
    let sign_in = "response_type=code&client_id=157730590492196864&scope=identify";
    app.dispatch(Action::OpenOAuthLink(sign_in.into()));
    app.apply(Event::OAuthResolved {
        query: sign_in.into(),
        result: Ok(chat::OAuthPreview {
            query: sign_in.into(),
            guild_install: false,
            guilds: vec![],
            wanted_guild: None,
            ..bot_preview(false)
        }),
    });
    app.dispatch(Action::AuthorizeOAuth);
    let effects = app.apply(Event::OAuthAuthorized {
        query: sign_in.into(),
        result: Ok("https://nicememe.website/?code=fake".into()),
    });
    assert!(matches!(
        effects.as_slice(),
        [Effect::OpenPage(page)] if page == "https://nicememe.website/?code=fake"
    ));
    assert!(app.state.oauth.is_none());

    // Discord's refusal stays in the dialog.
    app.dispatch(Action::OpenOAuthLink(query.into()));
    app.apply(Event::OAuthResolved {
        query: query.into(),
        result: Err("Unknown Application".into()),
    });
    let shown = app.state.oauth.clone().unwrap();
    assert!(shown.preview.is_none() && !shown.resolving);
    assert_eq!(shown.error.as_deref(), Some("Unknown Application"));

    // A link locked to a server she can't add apps to is refused, never
    // moved to another server.
    let locked_elsewhere =
        "client_id=157730590492196864&scope=bot&guild_id=30&disable_guild_select=true";
    app.dispatch(Action::OpenOAuthLink(locked_elsewhere.into()));
    app.apply(Event::OAuthResolved {
        query: locked_elsewhere.into(),
        result: Ok(chat::OAuthPreview {
            query: locked_elsewhere.into(),
            wanted_guild: Some("30".into()),
            ..bot_preview(true)
        }),
    });
    let shown = app.state.oauth.clone().unwrap();
    assert_eq!(shown.guild, None);
    assert!(shown.error.is_some());
    app.dispatch(Action::ChooseOAuthGuild("10".into()));
    assert_eq!(app.state.oauth.as_ref().unwrap().guild, None);
    assert!(app.dispatch(Action::AuthorizeOAuth).is_empty());
}

#[test]
#[cfg(feature = "discord")]
fn an_authorization_never_opens_an_address_that_isnt_a_web_page() {
    let sign_in = "response_type=code&client_id=157730590492196864&scope=identify";
    for next in [
        "myapp://cb?code=x",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://discord.com@evil.example/?code=x",
    ] {
        let mut app = discord_server();
        app.dispatch(Action::OpenOAuthLink(sign_in.into()));
        app.apply(Event::OAuthResolved {
            query: sign_in.into(),
            result: Ok(chat::OAuthPreview {
                query: sign_in.into(),
                name: "Alien App".into(),
                about: None,
                icon: None,
                bot: None,
                wants: vec!["Access your username, avatar, and banner"],
                permissions: None,
                controls_client: false,
                authorized: false,
                redirect: Some("myapp://cb".into()),
                guild_install: false,
                guild_locked: false,
                wanted_guild: None,
                guilds: vec![],
            }),
        });
        app.dispatch(Action::AuthorizeOAuth);
        let effects = app.apply(Event::OAuthAuthorized {
            query: sign_in.into(),
            result: Ok(next.into()),
        });
        assert!(effects.is_empty(), "{next}");
        let shown = app.state.oauth.clone().unwrap();
        assert!(shown.done, "{next}");
        assert_eq!(shown.next.as_deref(), Some(next), "shown to copy");
    }
}
