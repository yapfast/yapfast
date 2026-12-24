# Nitro, Shop and Quests

The three screens under Friends and Requests on the DM home. Each opens in
the conversation's place from a row of the DM list (`Action::OpenDmScreen`).
Its header shows the page's icon, section buttons and page-specific controls.
They are in the back and forward history like Friends and Requests, and need
a linked account (they are absent in the preview and a server).
Switching or unlinking accounts clears the pages, including purchase confirmations.
Replies from the previous session are discarded.

Everything on them that can be done without paying is native, and nothing
sends the user to discord.com. Yapfast has no checkout, so it does not sell
anything for money: the Nitro screen shows what Nitro gives and whether the
account has it and redeems a gift code or gift link typed into it (the gift's
own dialog, as for a link in a chat), and the Shop shows a product priced only in money with its
price and nothing to press. A product that costs Orbs is bought in Yapfast
with the account's Orbs. Claiming a quest's reward is asked of Discord by
Yapfast; when Discord wants a captcha first, its page opens in the browser as
[linking](README.md#account-linking) and joining a server do, and the claim
goes on once it is solved.

| Screen | Tabs | Native |
| --- | --- | --- |
| Quests | All Quests, Claimed Quests | The list with the first quest as the wide banner, each card's picture, game, sponsor, end date, reward, task, progress, in-app quest video playback, play heartbeats and its game's link; accepting a quest; claiming a finished quest's reward |
| Shop | Featured, Browse, Orbs Shop | Categories with banners, their products with pictures and prices, the account's Orbs, a search, one category alone; buying a product that costs Orbs |
| Nitro | Home, Perks, Plans, Compare | What Nitro gives, whether the account has it, redeeming a gift code or link (`Action::OpenGiftLink`, `gift::from_text` reads the code out of what was typed), each server's boost level and progress, Free against Nitro |

## The data

`yapfast-discord/src/quests.rs` and `shop.rs` read Discord's answers into the
core's types (`yapfast_core::storefront`), so the window builds without
Discord's crate. They are loaded by the core when a screen opens
(`Application::load_screen`) and again on **Refresh** or **Retry**
(`Action::RefreshQuests`, `Action::RefreshShop`); the Nitro screen needs
none.

The Discord HTTP client accepts gzip for API responses, including the Shop
catalog. File downloads ask for uncompressed bytes to preserve lengths and
range offsets. Featured builds at most eight category shelves and asks for
their pictures. Browse and Search cover the full catalog.

| Request | For |
| --- | --- |
| `GET /quests/@me` | The quests on offer, with the account's enrollment and progress |
| `GET /quests/@me/claimed` | The Claimed Quests tab |
| `POST /quests/{id}/enroll` | Accepting a quest (`Action::AcceptQuest`) |
| `POST /quests/{id}/claim-reward` | Claiming a finished quest's reward (`Action::ClaimQuest`); `errors` in the answer is the reason it failed |
| `GET /collectibles-categories?include_bundles=true` | The Shop's categories and products |
| `GET /users/@me/virtual-currency/balance` | The Orbs in the Shop's header |
| `POST /virtual-currency/skus/{sku}/redeem` | Buying a product with Orbs (`Action::BuyProduct`); no money is involved |

Both parsers read defensively: a field Discord has changed or left out loses
that field (a price, a picture), not the list. A product's price is shown as
Discord words it; Yapfast keeps none of its own, and the Nitro screen shows
no price either, as it varies by country.

A quest being accepted is in `QuestsPage::accepting` until Discord answers,
so a second press does nothing and its button reads "Accepting". On success
the quest turns `Accepted` with Discord's own progress; on failure the page
keeps its list and shows the reason with a Retry.

A reward being claimed is in `QuestsPage::claiming` the same way, its button
reading "Claiming". Discord may ask for a captcha first: the page is served on
the loopback address and opened in the browser (`Event::QuestCaptcha`,
`DiscordCommand::ClaimQuest`, the same `captcha::solving` loop as joining a
server), kept in `QuestsPage::captcha`, and the claim is sent again with the
solution. Some rewards need more than a claim (a shipping address); Discord
then refuses with its reason, which the page shows.

A product that costs Orbs shows **Buy** under its price. Pressing it asks
once more (`Pages::confirm`, "Buy for N" with Cancel beside it), because the
Orbs are spent for good; the second press sends `Action::BuyProduct`. The core
refuses it, asking Discord nothing, when the account's Orbs, as Discord last
said, fall short (`ShopPage::refused` says so), when the SKU is already being
bought (`ShopPage::buying`, the button reading "Buying") or was bought in this
run (`ShopPage::bought`, "Bought"), and for a product that Orbs do not buy.
When Discord answers, the Shop is read again, so the Orbs shown are Discord's.
A product priced only in money is never offered for purchase.

## The screens

`sidebar/destinations/` holds them: `mod.rs` (the header, the tabs, the
shared cards and helpers), `quests.rs`, `shop.rs`, `nitro.rs`. The tab each
screen shows, the Shop's search and its open category are `App::pages`
(`Pages`), changed by `Message::Pages`. The pictures a screen shows are asked
for through `destinations::pictures`, like the friends list's, and a card
holds a gradient (the quest's own colours, else the theme's greys) until its
picture arrives. Cards stand 1 to 3 across by the window's width, in a
column at most 1090 px wide.

Until a list has come, a screen says it is loading; on an error it says so
with a Retry; unlinked or in the preview it asks to link the account.

## Tests

- `yapfast-core`: `storefront.rs` (progress, search),
  `application/tests/storefront.rs` (loading on open, accepting, claiming with a
  captcha, quest video progress, the double press, errors).
- `yapfast-discord`: the parsers' unit tests (`quests.rs`, `shop.rs`, `gift.rs`).
- The fake Discord serves the quest and Shop catalogs, records enrollment and
  reward claims, and debits Orbs for purchases. The `storefront` service tests
  run against these routes with `scripts/test-fake-discord`.
- `yapfast-iced`: `tests/dm_destinations.rs` clicks through every screen: the
  tabs, accepting a quest, the claim, watching a quest video, the Shop's search,
  buying with Orbs after the second press, and Nitro gift redemption.

## Not done

Paying money (Nitro, gifts, products priced in money): Yapfast has no
checkout and sends nobody to discord.com for one, so the screens only show
what Discord lists. The price and Orbs shapes, and the Orbs purchase request
(`POST /virtual-currency/skus/{sku}/redeem` with a `checkout_session_id`), have
not been checked against a real account, and which products Discord lets Orbs
buy is read from the prices it lists (a currency named like an Orb). The Shop
shows no product page of its own.
