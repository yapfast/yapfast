//! The Quests and Shop screens' data: loaded from Discord when the screen
//! opens, refreshed when asked, and the one thing the Quests screen does
//! itself: accepting a quest, and claiming a finished quest's reward, which
//! may ask for a captcha that the browser shows, as joining a server does.
//! The Shop's products that cost Orbs are bought here too. What needs
//! Discord's own checkout, paying money, Yapfast doesn't offer.

use super::*;
use crate::storefront::{Category, Quest, QuestStatus};

/// How many seconds of a quest's video Discord is told of at a time.
const REPORT_EVERY: u64 = 5;

impl Application {
    /// What opening a screen of the DM list loads, if it shows Discord's
    /// quests or Shop.
    pub(super) fn load_screen(&mut self, screen: DmScreen) -> Vec<Effect> {
        match screen {
            DmScreen::Quests => self.load_quests(),
            DmScreen::Shop => self.load_shop(),
            DmScreen::Friends | DmScreen::Requests | DmScreen::Nitro | DmScreen::Discover => vec![],
        }
    }

    pub(super) fn load_quests(&mut self) -> Vec<Effect> {
        if self.state.preview || !self.state.discord_online || self.state.quests.loading {
            return vec![];
        }
        self.state.quests.loading = true;
        self.state.quests.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::LoadQuests {
                generation: self.state.storefront_generation,
            },
        ))]
    }

    pub(super) fn quests_loaded(
        &mut self,
        result: Result<(Vec<Quest>, Vec<Quest>), String>,
    ) -> Vec<Effect> {
        let page = &mut self.state.quests;
        page.loading = false;
        match result {
            Ok((offered, claimed)) => {
                page.offered = offered;
                page.claimed = claimed;
                page.loaded = true;
            }
            Err(error) => page.error = Some(error),
        }
        vec![]
    }

    /// Accepts a quest that is on offer, once at a time.
    pub(super) fn accept_quest(&mut self, id: String) -> Vec<Effect> {
        let page = &mut self.state.quests;
        if self.state.preview
            || !self.state.discord_online
            || page.accepting.contains(&id)
            || !page
                .offered
                .iter()
                .any(|quest| quest.id == id && quest.status == QuestStatus::Available)
        {
            return vec![];
        }
        page.accepting.push(id.clone());
        page.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::AcceptQuest {
                generation: self.state.storefront_generation,
                id,
            },
        ))]
    }

    pub(super) fn quest_accepted(&mut self, id: String, result: Result<(), String>) -> Vec<Effect> {
        let page = &mut self.state.quests;
        page.accepting.retain(|accepting| *accepting != id);
        match result {
            Ok(()) => {
                if let Some(quest) = page.offered.iter_mut().find(|quest| quest.id == id) {
                    quest.status = QuestStatus::Accepted;
                }
                // Discord's own numbers replace the guess.
                self.load_quests()
            }
            Err(error) => {
                // A quest that Discord refuses may have ended since the list
                // came: the list is read again, and says why it was refused.
                let reload = self.load_quests();
                self.state.quests.error = Some(error);
                reload
            }
        }
    }

    /// Plays the video of a quest of watching that was accepted, at most
    /// `width` by `height` pixels. What it has watched so far, Discord
    /// already counts.
    pub(super) fn play_quest_video(&mut self, id: String, width: u32, height: u32) -> Vec<Effect> {
        let page = &mut self.state.quests;
        if self.state.preview || !self.state.discord_online {
            return vec![];
        }
        let Some((url, progress)) = page
            .offered
            .iter()
            .find(|quest| quest.id == id && quest.status == QuestStatus::Accepted)
            .and_then(|quest| Some((quest.video.as_ref()?.url.clone(), quest.progress)))
        else {
            return vec![];
        };
        page.watching = Some((id.clone(), progress));
        page.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::PlayQuestVideo {
                id,
                url,
                width,
                height,
                speakers: self.state.voice.speaker.clone(),
            },
        ))]
    }

    /// The quest's video is `at_ms` into its playing: Discord hears of it
    /// every few seconds, as a person's watching counts.
    pub(super) fn quest_video_at(&mut self, at_ms: u64) -> Vec<Effect> {
        self.report_quest_video(at_ms / 1000, REPORT_EVERY)
    }

    /// Tells Discord the quest's video playing has reached `seconds`, if
    /// that's `least` seconds past what it was last told.
    fn report_quest_video(&mut self, seconds: u64, least: u64) -> Vec<Effect> {
        let Some(id) = self
            .state
            .video
            .as_ref()
            .filter(|video| video.room == crate::chat::QUEST_VIDEO_ROOM)
            .map(|video| video.item.clone())
        else {
            return vec![];
        };
        let page = &mut self.state.quests;
        let Some((_, reported)) = page
            .watching
            .as_mut()
            .filter(|(watching, reported)| *watching == id && seconds >= reported + least)
        else {
            return vec![];
        };
        let Some(target) = page
            .offered
            .iter()
            .find(|quest| quest.id == id && quest.status == QuestStatus::Accepted)
            .map(|quest| quest.target)
        else {
            return vec![];
        };
        *reported = seconds;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ReportQuestVideo {
                generation: self.state.storefront_generation,
                id,
                seconds,
                target,
            },
        ))]
    }

    /// The quest's video played to its end: Discord hears of all of it.
    pub(super) fn quest_video_ended(&mut self) -> Vec<Effect> {
        let Some(seconds) = self
            .state
            .video
            .as_ref()
            .filter(|video| video.room == crate::chat::QUEST_VIDEO_ROOM && video.ended)
            .and_then(|video| video.duration_ms)
        else {
            return vec![];
        };
        self.report_quest_video(seconds.div_ceil(1000), 1)
    }

    /// What Discord counts of a quest's video watched.
    pub(super) fn quest_progress(
        &mut self,
        id: String,
        result: Result<(QuestStatus, u64), String>,
    ) -> Vec<Effect> {
        let page = &mut self.state.quests;
        let (status, done) = match result {
            Ok(counted) => counted,
            Err(error) => {
                page.error = Some(error);
                return vec![];
            }
        };
        let Some(quest) = page.offered.iter_mut().find(|quest| quest.id == id) else {
            return vec![];
        };
        quest.progress = quest.progress.max(done);
        // Only forward: an answer that says less of a quest than the list
        // did, is not taken for the quest having gone back.
        if matches!(status, QuestStatus::Completed | QuestStatus::Claimed)
            && quest.status == QuestStatus::Accepted
        {
            quest.status = QuestStatus::Completed;
            // Discord's own numbers and the reward's state.
            return self.load_quests();
        }
        vec![]
    }

    /// Claims the reward of a quest that is done, once at a time.
    pub(super) fn claim_quest(&mut self, id: String) -> Vec<Effect> {
        let page = &mut self.state.quests;
        if self.state.preview
            || !self.state.discord_online
            || page.claiming.contains(&id)
            || !page
                .offered
                .iter()
                .any(|quest| quest.id == id && quest.status == QuestStatus::Completed)
        {
            return vec![];
        }
        page.claiming.push(id.clone());
        page.error = None;
        page.captcha = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ClaimQuest {
                generation: self.state.storefront_generation,
                id,
            },
        ))]
    }

    /// Opens the page with the captcha Discord asked for before a claim.
    pub(super) fn quest_captcha(&mut self, id: String, page: String) -> Vec<Effect> {
        let quests = &mut self.state.quests;
        if !quests.claiming.contains(&id) {
            return vec![];
        }
        quests.captcha = Some(page.clone());
        vec![Effect::OpenPage(page)]
    }

    pub(super) fn quest_claimed(&mut self, id: String, result: Result<(), String>) -> Vec<Effect> {
        let page = &mut self.state.quests;
        page.claiming.retain(|claiming| *claiming != id);
        page.captcha = None;
        match result {
            Ok(()) => {
                if let Some(quest) = page.offered.iter_mut().find(|quest| quest.id == id) {
                    quest.status = QuestStatus::Claimed;
                }
                // The claimed list now holds it.
                self.load_quests()
            }
            Err(error) => {
                page.error = Some(error);
                vec![]
            }
        }
    }

    /// Buys a product that costs Orbs, once at a time and only with Orbs
    /// enough: Discord's number is the account's, and when it hasn't been
    /// read the purchase is left to Discord to refuse.
    pub(super) fn buy_product(&mut self, sku: String) -> Vec<Effect> {
        let page = &mut self.state.shop;
        let Some(cost) = page.cost(&sku) else {
            return vec![];
        };
        if self.state.preview
            || !self.state.discord_online
            || page.buying.contains(&sku)
            || page.bought.contains(&sku)
        {
            return vec![];
        }
        if page.orbs.is_some_and(|orbs| orbs < cost) {
            page.refused = Some("You don't have enough Orbs.".to_owned());
            return vec![];
        }
        page.buying.push(sku.clone());
        page.refused = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::BuyProduct {
                generation: self.state.storefront_generation,
                sku,
            },
        ))]
    }

    pub(super) fn product_bought(
        &mut self,
        sku: String,
        result: Result<(), String>,
    ) -> Vec<Effect> {
        let page = &mut self.state.shop;
        page.buying.retain(|buying| *buying != sku);
        match result {
            Ok(()) => {
                page.bought.push(sku);
                // The Orbs left are Discord's number.
                self.load_shop()
            }
            Err(error) => {
                page.refused = Some(error);
                vec![]
            }
        }
    }

    pub(super) fn load_shop(&mut self) -> Vec<Effect> {
        if self.state.preview || !self.state.discord_online || self.state.shop.loading {
            return vec![];
        }
        self.state.shop.loading = true;
        self.state.shop.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::LoadShop {
                generation: self.state.storefront_generation,
            },
        ))]
    }

    pub(super) fn shop_loaded(
        &mut self,
        result: Result<(Vec<Category>, Option<u64>), String>,
    ) -> Vec<Effect> {
        let page = &mut self.state.shop;
        page.loading = false;
        match result {
            Ok((categories, orbs)) => {
                page.categories = categories;
                page.orbs = orbs;
                page.loaded = true;
                page.error = None;
            }
            Err(error) => page.error = Some(error),
        }
        vec![]
    }
}
