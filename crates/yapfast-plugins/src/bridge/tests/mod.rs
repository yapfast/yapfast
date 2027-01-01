use super::*;
use crate::grants::Grants;
use crate::network::NetworkGate;
use yapfast_plugin_api::PluginManifest;
use yapfast_plugin_api::event::Network;

mod fixtures;
mod harness;
mod http;
mod stub_world;
use fixtures::*;
use harness::*;
use stub_world::StubWorld;

mod runtime {
    use super::*;

    mod budgets;
    mod dependencies;
    mod events;
    mod installation;
    mod lifecycle;
    mod room_activation;
    mod settings;
}

mod permissions {
    use super::*;

    mod network_consent;
    mod powerful;
    mod privacy;
    mod sockets;
}

mod host_calls {
    use super::*;

    mod account;
    mod actions;
    mod assets;
    mod gestures;
    mod messages;
    mod reads;
    mod social;
    mod sounds;
    mod voice;
}

mod hooks {
    use super::*;

    mod interception;
    mod links;
    mod notifications;
    mod sends;
    mod switcher;
    mod uploads;
}

mod interface {
    use super::*;

    mod decorations;
    mod dialogs;
    mod identity;
    mod inline_decorations;
    mod panes;
    mod places;
    mod rendering;
    mod row_marks;
    mod sidebar;
    mod syntax_highlighting;
}
