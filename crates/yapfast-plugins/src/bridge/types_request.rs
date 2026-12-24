use super::*;

/// What the application's calls hand the supervisor.
pub(super) enum Request {
    /// Load and activate these plugins.
    Activate { plugins: Vec<PluginId> },
    /// What the person allows the helper: its whole memory budget and how long
    /// an instance may sit without a call before it is evicted. Sent as
    /// [`ToHelper::Limits`] to a helper that is running; one that starts later
    /// is given the pair after its `Ready`, so this is never a reason to start
    /// a process.
    Limits { memory_mib: u32, idle_minutes: u32 },
    /// Drop one plugin's instance, keeping what it handed over.
    Deactivate { plugin: PluginId },
    /// One event for one subscribed plugin.
    Event {
        plugin: PluginId,
        event: Arc<SharedEvent>,
    },
    /// A send waiting on a hook chain; the request boxed, since a hook's
    /// subject (a notification's) is the largest thing a request carries.
    Hook {
        held: HeldSend,
        request: Box<HookRequest>,
    },
    /// A command a person typed.
    Command {
        plugin: PluginId,
        invocation: CommandInvocation,
    },
    /// What a plugin draws under a message on screen, asked on the row's
    /// behalf: the answer comes back as [`FromHelper::Decorated`].
    Decorate {
        plugin: PluginId,
        request: yapfast_plugin_api::message::DecorateRequest,
    },
    /// How a plugin says one person looks, asked once per person and server:
    /// the answer comes back as [`FromHelper::Identity`].
    Identity {
        plugin: PluginId,
        request: yapfast_plugin_api::identity::IdentityRequest,
    },
    /// What a plugin badges one person in the member list with: the answer
    /// comes back as [`FromHelper::MemberDecorated`].
    DecorateMember {
        plugin: PluginId,
        request: yapfast_plugin_api::message::DecorateMemberRequest,
    },
    /// Something the person did with what a plugin drew, for its `yf_input`.
    ///
    /// Nothing comes back: a plugin that wants to be seen says so with a host
    /// call or by drawing again, and the interface has already changed.
    Input {
        plugin: PluginId,
        input: yapfast_plugin_api::message::InputEvent,
    },
    /// What a plugin makes of one code block on screen: the answer comes back as
    /// [`FromHelper::CodeBlock`].
    CodeBlock {
        plugin: PluginId,
        request: yapfast_plugin_api::code::CodeBlockRequest,
    },
    /// Replace a plugin with what the store holds now, with the plugins that
    /// need it stopped first and started again after.
    Swap {
        plugin: PluginId,
        /// The dependents, outermost first: the order to stop them in.
        stop: Vec<PluginId>,
        /// The same plugins the other way round: the order to start them in.
        start: Vec<PluginId>,
    },
    /// Watch a plugin's folder and reload it when its files change.
    Watch { plugin: PluginId, folder: PathBuf },
    /// Drop these instances now, for a reason the helper can't know.
    Evict { plugins: Vec<PluginId> },
    /// A plugin's settings changed, or a widget of one was used: the answer to
    /// the `settings.on_change` call it asked with.
    SettingsNews {
        plugin: PluginId,
        news: SettingsNews,
    },
    /// What the application did with a call it answered, handed back to the
    /// guest under its own number.
    CallAnswer {
        plugin: PluginId,
        call: u64,
        answer: HostReturn,
    },
    /// The person answered a powerful capability's first-use question: the
    /// calls that waited on it go ahead, or are refused.
    PowerfulAnswered {
        plugin: PluginId,
        capability: Capability,
        allow: bool,
    },
    /// Fetch a picture from the web that a plugin's drawing shows.
    WebPicture { plugin: PluginId, url: String },
    /// The application is going away.
    Shutdown,
}

/// How a session ended.
pub(super) enum Ending {
    /// The parent asked for it.
    Asked,
    /// Nothing was left to run, so the helper went, as it is meant to.
    Idle,
    /// It went when it shouldn't have.
    Gone(&'static str),
}

impl Request {
    pub(super) fn fail_hook(self, shared: &Shared, why: &str) {
        if let Self::Hook { held, .. } = self {
            held.fail_chain(shared, why);
        }
    }
}
