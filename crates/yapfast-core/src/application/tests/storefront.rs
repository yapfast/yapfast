//! The Quests and Shop screens: loading their data when they open, and
//! accepting a quest, the boosts the account can give a server, the servers
//! of the list, and the gifts the composer offers to give.

use yapfast_discord::service::{Snapshot, Status};

use super::*;
use crate::storefront::{Category, Product, Quest, QuestStatus, QuestTask, QuestVideo};

fn online() -> Application {
    let mut app = Application::default();
    app.apply(discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::DirectMessages));
    app
}

fn quest(id: &str, status: QuestStatus) -> Quest {
    Quest {
        id: id.into(),
        name: format!("Quest {id}"),
        status,
        target: 900,
        ..Quest::default()
    }
}

fn asks(effects: &[Effect], wanted: fn(&DiscordCommand) -> bool) -> bool {
    effects.iter().any(
        |effect| matches!(effect, Effect::Backend(Command::Discord(command)) if wanted(command)),
    )
}

#[test]
fn opening_quests_loads_them_once_at_a_time() {
    let mut app = online();
    let effects = app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    assert!(asks(&effects, |c| matches!(
        c,
        DiscordCommand::LoadQuests { .. }
    )));
    assert!(app.state.quests.loading);

    // Opening it again while Discord hasn't answered asks nothing more.
    let again = app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    assert!(!asks(&again, |c| matches!(
        c,
        DiscordCommand::LoadQuests { .. }
    )));
    assert!(app.dispatch(Action::RefreshQuests).is_empty());

    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((
            vec![quest("1", QuestStatus::Available)],
            vec![quest("9", QuestStatus::Claimed)],
        )),
    });
    let page = &app.state.quests;
    assert!(page.loaded && !page.loading && page.error.is_none());
    assert_eq!((page.offered.len(), page.claimed.len()), (1, 1));

    // Coming back to the screen from another one refreshes what it shows.
    app.dispatch(Action::OpenDmScreen(DmScreen::Friends));
    let back = app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    assert!(asks(&back, |c| matches!(
        c,
        DiscordCommand::LoadQuests { .. }
    )));
}

#[test]
fn quests_that_fail_to_load_say_why_and_keep_the_last_list() {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((vec![quest("1", QuestStatus::Available)], vec![])),
    });
    app.dispatch(Action::RefreshQuests);
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Err("Discord is down.".into()),
    });
    let page = &app.state.quests;
    assert_eq!(page.error.as_deref(), Some("Discord is down."));
    assert!(!page.loading);
    assert_eq!(page.offered.len(), 1);
}

#[test]
fn the_screens_load_nothing_without_discord_or_in_the_preview() {
    let mut offline = Application::default();
    offline.dispatch(Action::Navigate(Navigation::DirectMessages));
    for screen in [DmScreen::Quests, DmScreen::Shop] {
        let effects = offline.dispatch(Action::OpenDmScreen(screen));
        assert!(!asks(&effects, |c| matches!(
            c,
            DiscordCommand::LoadQuests { .. } | DiscordCommand::LoadShop { .. }
        )));
    }
    assert!(!offline.state.quests.loading && !offline.state.shop.loading);

    // Nitro and the Friends screen have nothing to load.
    let mut app = online();
    let effects = app.dispatch(Action::OpenDmScreen(DmScreen::Nitro));
    assert!(!asks(&effects, |c| matches!(
        c,
        DiscordCommand::LoadQuests { .. } | DiscordCommand::LoadShop { .. }
    )));
}

#[test]
fn accepts_a_quest_that_is_on_offer() {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((
            vec![
                quest("1", QuestStatus::Available),
                quest("2", QuestStatus::Accepted),
            ],
            vec![],
        )),
    });

    // One that is already accepted, or unknown, is left alone.
    assert!(app.dispatch(Action::AcceptQuest("2".into())).is_empty());
    assert!(app.dispatch(Action::AcceptQuest("7".into())).is_empty());

    assert!(matches!(
        app.dispatch(Action::AcceptQuest("1".into())).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::AcceptQuest { id, .. }))] if id == "1"
    ));
    assert_eq!(app.state.quests.accepting, ["1"]);
    assert!(
        app.dispatch(Action::AcceptQuest("1".into())).is_empty(),
        "one answer at a time"
    );

    // Accepted, it shows as such at once, and Discord's own numbers are
    // asked for.
    let effects = app.apply(Event::QuestAccepted {
        generation: 0,
        id: "1".into(),
        result: Ok(()),
    });
    assert!(asks(&effects, |c| matches!(
        c,
        DiscordCommand::LoadQuests { .. }
    )));
    assert!(app.state.quests.accepting.is_empty());
    assert_eq!(app.state.quests.offered[0].status, QuestStatus::Accepted);
}

#[test]
fn a_refused_quest_stays_on_offer_and_says_why() {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((vec![quest("1", QuestStatus::Available)], vec![])),
    });
    app.dispatch(Action::AcceptQuest("1".into()));
    app.apply(Event::QuestAccepted {
        generation: 0,
        id: "1".into(),
        result: Err("Discord refused.".into()),
    });
    let page = &app.state.quests;
    assert_eq!(page.error.as_deref(), Some("Discord refused."));
    assert!(page.accepting.is_empty());
    assert_eq!(page.offered[0].status, QuestStatus::Available);
    // And it can be tried again.
    assert!(!app.dispatch(Action::AcceptQuest("1".into())).is_empty());
}

/// A quest of watching with a video, `progress` seconds of it done.
fn watchable(id: &str, status: QuestStatus, progress: u64) -> Quest {
    Quest {
        task: QuestTask::Watch,
        video: Some(QuestVideo {
            url: format!("https://cdn.discordapp.com/quests/{id}/video.mp4"),
            thumbnail: None,
        }),
        progress,
        ..quest(id, status)
    }
}

fn quest_video(id: &str, ended: bool) -> chat::Video {
    chat::Video {
        room: chat::QUEST_VIDEO_ROOM.into(),
        item: id.into(),
        index: 0,
        frames: None,
        duration_ms: Some(900_400),
        played_ms: ended.then_some(900_400),
        size: Some((1280, 720)),
        loading: false,
        playing: !ended,
        ended,
        audio: false,
        sound: true,
        muted: false,
        volume: 1.0,
        error: None,
    }
}

#[test]
fn plays_the_video_of_an_accepted_quest_and_tells_discord_how_much_was_watched() {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((
            vec![
                watchable("1", QuestStatus::Accepted, 20),
                watchable("2", QuestStatus::Available, 0),
                quest("3", QuestStatus::Accepted),
            ],
            vec![],
        )),
    });
    let play = |id: &str| Action::PlayQuestVideo {
        id: id.into(),
        width: 1280,
        height: 720,
    };

    // Only an accepted quest that has a video plays.
    for id in ["2", "3", "7"] {
        assert!(app.dispatch(play(id)).is_empty(), "quest {id}");
    }
    assert!(matches!(
        app.dispatch(play("1")).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::PlayQuestVideo {
            id, url, width: 1280, ..
        }))] if id == "1" && url.ends_with("/1/video.mp4")
    ));
    assert_eq!(app.state.quests.watching, Some(("1".into(), 20)));

    // The video belongs to the Quests screen, no conversation.
    app.apply(Event::Video(Some(quest_video("1", false))));
    assert!(app.state.video.is_some());

    // Discord hears of it every five seconds past what it knew, not
    // before.
    assert!(app.dispatch(Action::QuestVideoAt(23_000)).is_empty());
    assert!(matches!(
        app.dispatch(Action::QuestVideoAt(26_500)).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ReportQuestVideo {
            id, seconds: 26, target: 900, ..
        }))] if id == "1"
    ));
    assert!(
        app.dispatch(Action::QuestVideoAt(30_000)).is_empty(),
        "four seconds on"
    );
    assert!(
        !app.dispatch(Action::QuestVideoAt(31_000)).is_empty(),
        "five seconds on"
    );

    // At its end, all of it is told, once.
    let effects = app.apply(Event::Video(Some(quest_video("1", true))));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::ReportQuestVideo { seconds: 901, .. }
        ))]
    ));
    assert!(
        app.apply(Event::Video(Some(quest_video("1", true))))
            .is_empty()
    );
}

#[test]
fn switching_accounts_discards_storefront_state_and_late_results() {
    let mut app = online();
    app.apply(Event::ShopLoaded {
        generation: 0,
        result: Ok((Vec::new(), Some(500))),
    });
    assert_eq!(app.state.shop.orbs, Some(500));

    app.apply(Event::DiscordSwitched);
    assert_eq!(app.state.shop.orbs, None);

    app.apply(Event::ShopLoaded {
        generation: 0,
        result: Ok((Vec::new(), Some(500))),
    });
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((Vec::new(), Vec::new())),
    });
    assert_eq!(app.state.shop.orbs, None);
    assert!(!app.state.quests.loaded);

    app.apply(Event::ShopLoaded {
        generation: app.state.storefront_generation,
        result: Ok((Vec::new(), Some(20))),
    });
    assert_eq!(app.state.shop.orbs, Some(20));
}

#[test]
fn a_quest_finished_by_its_video_waits_to_be_claimed() {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((vec![watchable("1", QuestStatus::Accepted, 800)], vec![])),
    });

    // A count that says less than the list did moves nothing back.
    let effects = app.apply(Event::QuestProgress {
        generation: 0,
        id: "1".into(),
        result: Ok((QuestStatus::Available, 0)),
    });
    assert!(effects.is_empty());
    let quest = &app.state.quests.offered[0];
    assert_eq!((quest.status, quest.progress), (QuestStatus::Accepted, 800));

    let effects = app.apply(Event::QuestProgress {
        generation: 0,
        id: "1".into(),
        result: Ok((QuestStatus::Accepted, 850)),
    });
    assert!(effects.is_empty());
    assert_eq!(app.state.quests.offered[0].progress, 850);

    // Done, it can be claimed, and the list is read again.
    let effects = app.apply(Event::QuestProgress {
        generation: 0,
        id: "1".into(),
        result: Ok((QuestStatus::Completed, 900)),
    });
    assert!(asks(&effects, |c| matches!(
        c,
        DiscordCommand::LoadQuests { .. }
    )));
    assert_eq!(app.state.quests.offered[0].status, QuestStatus::Completed);

    app.apply(Event::QuestProgress {
        generation: 0,
        id: "1".into(),
        result: Err("Couldn't count the video.".into()),
    });
    assert_eq!(
        app.state.quests.error.as_deref(),
        Some("Couldn't count the video.")
    );
}

#[test]
fn claims_the_reward_of_a_finished_quest_and_opens_its_captcha() {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((
            vec![
                quest("1", QuestStatus::Completed),
                quest("2", QuestStatus::Accepted),
                quest("3", QuestStatus::Available),
            ],
            vec![],
        )),
    });

    // Only a finished quest can be claimed.
    assert!(app.dispatch(Action::ClaimQuest("2".into())).is_empty());
    assert!(app.dispatch(Action::ClaimQuest("3".into())).is_empty());
    assert!(app.dispatch(Action::ClaimQuest("7".into())).is_empty());

    assert!(matches!(
        app.dispatch(Action::ClaimQuest("1".into())).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ClaimQuest { id, .. }))] if id == "1"
    ));
    assert_eq!(app.state.quests.claiming, ["1"]);
    assert!(
        app.dispatch(Action::ClaimQuest("1".into())).is_empty(),
        "one answer at a time"
    );

    // A captcha's page opens in the browser, and is kept.
    let effects = app.apply(Event::QuestCaptcha {
        generation: 0,
        id: "1".into(),
        page: "http://127.0.0.1:9/".into(),
    });
    assert!(matches!(
        effects.as_slice(),
        [Effect::OpenPage(page)] if page == "http://127.0.0.1:9/"
    ));
    assert_eq!(
        app.state.quests.captcha.as_deref(),
        Some("http://127.0.0.1:9/")
    );
    // One for a quest that isn't being claimed is ignored.
    assert!(
        app.apply(Event::QuestCaptcha {
            generation: 0,
            id: "2".into(),
            page: "http://127.0.0.1:9/".into(),
        })
        .is_empty()
    );

    // Claimed, it shows as such at once, and Discord's lists are asked for.
    let effects = app.apply(Event::QuestClaimed {
        generation: 0,
        id: "1".into(),
        result: Ok(()),
    });
    assert!(asks(&effects, |c| matches!(
        c,
        DiscordCommand::LoadQuests { .. }
    )));
    let page = &app.state.quests;
    assert!(page.claiming.is_empty());
    assert_eq!(page.captcha, None);
    assert_eq!(page.offered[0].status, QuestStatus::Claimed);
}

#[test]
fn a_refused_claim_stays_claimable_and_says_why() {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Quests));
    app.apply(Event::QuestsLoaded {
        generation: 0,
        result: Ok((vec![quest("1", QuestStatus::Completed)], vec![])),
    });
    app.dispatch(Action::ClaimQuest("1".into()));
    app.apply(Event::QuestClaimed {
        generation: 0,
        id: "1".into(),
        result: Err("Couldn't claim the reward: no.".into()),
    });
    let page = &app.state.quests;
    assert_eq!(
        page.error.as_deref(),
        Some("Couldn't claim the reward: no.")
    );
    assert!(page.claiming.is_empty());
    assert_eq!(page.offered[0].status, QuestStatus::Completed);
    assert!(!app.dispatch(Action::ClaimQuest("1".into())).is_empty());
}

#[test]
fn opening_the_shop_loads_its_categories_and_orbs() {
    let mut app = online();
    let effects = app.dispatch(Action::OpenDmScreen(DmScreen::Shop));
    assert!(asks(&effects, |c| matches!(
        c,
        DiscordCommand::LoadShop { .. }
    )));
    assert!(
        app.dispatch(Action::RefreshShop).is_empty(),
        "already asked"
    );

    app.apply(Event::ShopLoaded {
        generation: 0,
        result: Ok((
            vec![Category {
                sku: "1".into(),
                name: "Vice City".into(),
                products: vec![Product {
                    sku: "11".into(),
                    name: "Palm".into(),
                    ..Product::default()
                }],
                ..Category::default()
            }],
            Some(550),
        )),
    });
    let shop = &app.state.shop;
    assert!(shop.loaded && !shop.loading);
    assert_eq!((shop.categories.len(), shop.orbs), (1, Some(550)));

    app.dispatch(Action::RefreshShop);
    app.apply(Event::ShopLoaded {
        generation: 0,
        result: Err("No shop today.".into()),
    });
    assert_eq!(app.state.shop.error.as_deref(), Some("No shop today."));
    assert_eq!(app.state.shop.categories.len(), 1, "the last list stays");
}

/// A Shop with one product that costs Orbs, and the account's Orbs.
fn stocked_shop(orbs: Option<u64>) -> Application {
    let mut app = online();
    app.dispatch(Action::OpenDmScreen(DmScreen::Shop));
    app.apply(Event::ShopLoaded {
        generation: 0,
        result: Ok((
            vec![Category {
                sku: "1".into(),
                name: "Vice City".into(),
                products: vec![
                    Product {
                        sku: "11".into(),
                        name: "Palm".into(),
                        orbs: Some(400),
                        ..Product::default()
                    },
                    Product {
                        sku: "12".into(),
                        name: "Neon".into(),
                        price: Some("$8.99".into()),
                        ..Product::default()
                    },
                ],
                ..Category::default()
            }],
            orbs,
        )),
    });
    app
}

#[test]
fn buys_a_product_that_costs_orbs_once_and_reads_the_orbs_again() {
    let mut app = stocked_shop(Some(550));
    let effects = app.dispatch(Action::BuyProduct("11".into()));
    assert!(asks(
        &effects,
        |c| matches!(c, DiscordCommand::BuyProduct { sku, .. } if sku == "11")
    ));
    assert_eq!(app.state.shop.buying, ["11"]);

    // A second press while Discord hasn't answered buys nothing more.
    assert!(app.dispatch(Action::BuyProduct("11".into())).is_empty());

    let after = app.apply(Event::ProductBought {
        generation: 0,
        sku: "11".into(),
        result: Ok(()),
    });
    let shop = &app.state.shop;
    assert!(shop.buying.is_empty());
    assert_eq!(shop.bought, ["11"]);
    assert!(shop.refused.is_none());
    assert!(
        asks(&after, |c| matches!(c, DiscordCommand::LoadShop { .. })),
        "Discord's own number of Orbs left replaces the old one"
    );

    // What is bought is not bought again.
    assert!(app.dispatch(Action::BuyProduct("11".into())).is_empty());
}

#[test]
fn a_purchase_without_the_orbs_for_it_is_not_asked_of_discord() {
    let mut app = stocked_shop(Some(399));
    assert!(app.dispatch(Action::BuyProduct("11".into())).is_empty());
    let shop = &app.state.shop;
    assert!(shop.buying.is_empty());
    assert_eq!(shop.refused.as_deref(), Some("You don't have enough Orbs."));
}

#[test]
fn a_product_priced_in_money_has_no_purchase_in_yapfast() {
    let mut app = stocked_shop(Some(5000));
    assert!(app.dispatch(Action::BuyProduct("12".into())).is_empty());
    assert!(
        app.dispatch(Action::BuyProduct("nothing".into()))
            .is_empty()
    );
    assert!(app.state.shop.buying.is_empty());
}

#[test]
fn a_refused_purchase_says_why_and_can_be_tried_again() {
    let mut app = stocked_shop(None);
    app.dispatch(Action::BuyProduct("11".into()));
    app.apply(Event::ProductBought {
        generation: 0,
        sku: "11".into(),
        result: Err("Discord didn't sell it.".into()),
    });
    let shop = &app.state.shop;
    assert_eq!(shop.refused.as_deref(), Some("Discord didn't sell it."));
    assert!(shop.buying.is_empty() && shop.bought.is_empty());
    assert!(!app.dispatch(Action::BuyProduct("11".into())).is_empty());
    assert!(
        app.state.shop.refused.is_none(),
        "asking again clears the old answer"
    );
}
