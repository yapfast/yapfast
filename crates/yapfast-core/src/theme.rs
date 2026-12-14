//! The window's colours as data: a full set of them, the themes Yapfast
//! comes with, and the person's own as `layout.json` keeps them. The window
//! paints with them in its own colour type; see docs/themes.md.

/// A colour as `0xaarrggbb`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Colour(u32);

impl Colour {
    /// Opaque `#rrggbb`.
    pub const fn rgb(hex: u32) -> Self {
        Self(0xff00_0000 | hex)
    }

    /// `#rrggbbaa`: a colour with its alpha last.
    pub const fn rgba(hex: u32) -> Self {
        Self(hex.rotate_right(8))
    }

    /// From `0xaarrggbb`.
    pub const fn from_argb(argb: u32) -> Self {
        Self(argb)
    }

    pub const fn argb(self) -> u32 {
        self.0
    }

    /// `0xrrggbb`, without the alpha.
    pub const fn rgb_part(self) -> u32 {
        self.0 & 0xff_ffff
    }

    pub const fn red(self) -> u8 {
        (self.0 >> 16) as u8
    }

    pub const fn green(self) -> u8 {
        (self.0 >> 8) as u8
    }

    pub const fn blue(self) -> u8 {
        self.0 as u8
    }

    pub const fn alpha(self) -> u8 {
        (self.0 >> 24) as u8
    }
}

const fn rgb(hex: u32) -> Colour {
    Colour::rgb(hex)
}

const fn rgba(hex: u32) -> Colour {
    Colour::rgba(hex)
}

/// `name` with `-` for `_`, for [`Theme::TOKENS`]; `N` is its length.
const fn token_bytes<const N: usize>(name: &str) -> [u8; N] {
    let name = name.as_bytes();
    let mut token = [0; N];
    let mut index = 0;
    while index < N {
        token[index] = match name[index] {
            b'_' => b'-',
            byte => byte,
        };
        index += 1;
    }
    token
}

/// Declares `Theme` with one field per colour.
macro_rules! theme {
    ($($name:ident,)*) => {
        /// A full set of the window's colours, and whether they make a dark
        /// theme.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Theme {
            pub dark: bool,
            $(pub $name: Colour,)*
        }

        impl Theme {
            /// Each colour's name, as `layout.json` has it but with `_` for
            /// `-`, in the order of [`Self::colour`].
            pub const NAMES: &[&str] = &[$(stringify!($name),)*];

            /// Each colour's name as `layout.json` and a theme package's
            /// `theme.json` write it (`row-hover`), in the order of
            /// [`Self::colour`]: [`Self::NAMES`] with `-` for `_`.
            pub const TOKENS: &[&str] = &[$({
                const BYTES: [u8; stringify!($name).len()] = token_bytes(stringify!($name));
                match std::str::from_utf8(&BYTES) {
                    Ok(token) => token,
                    Err(_) => panic!("a colour's name is ASCII"),
                }
            },)*];

            pub fn colour(&self, index: usize) -> Option<Colour> {
                [$(self.$name,)*].get(index).copied()
            }

            pub fn colour_mut(&mut self, index: usize) -> Option<&mut Colour> {
                [$(&mut self.$name,)*].into_iter().nth(index)
            }
        }
    };
}

theme! {
    rail,
    sidebar,
    panel,
    chat,
    stage,
    raised,
    field,
    sunken,
    hover,
    active,
    row_hover,
    line,
    edge,
    outline,
    outline_chat,
    outline_field,
    text,
    secondary,
    muted,
    faint,
    accent,
    accent_hover,
    on_accent,
    accent_soft,
    danger,
    danger_hover,
    on_danger,
    mention_direct,
    mention_everyone,
    mention_role,
    mention_low,
    on_mention,
    live,
    loud,
    link,
    button_default,
    button_default_hover,
    overlay,
    shimmer,
    reply_spine,
    tooltip,
    avatar,
}

/// The colours of the badges that count a mention of each kind but a
/// direct one, which follows each theme's red. Discord's own hues, in every
/// theme, as its badges are the same on a light ground and a dark one: its
/// blurple for @everyone, a teal for a role, a grey for a low-importance
/// ping, with white ink.
const MENTION_EVERYONE: Colour = rgb(0x5865f2);
const MENTION_ROLE: Colour = rgb(0x2a666e);
const MENTION_LOW: Colour = rgb(0x4e5058);
const ON_MENTION: Colour = rgb(0xffffff);

/// Yapfast's own colours: layered graphite with a marigold accent.
pub const YAP: Theme = Theme {
    dark: true,
    rail: rgb(0x111215),
    sidebar: rgb(0x17181c),
    panel: rgb(0x121316),
    chat: rgb(0x1e1f24),
    stage: rgb(0x1e1f24),
    raised: rgb(0x26272e),
    field: rgb(0x2a2b32),
    sunken: rgb(0x0e0f12),
    hover: rgb(0x222329),
    active: rgb(0x2c2d35),
    row_hover: rgb(0x1a1b20),
    line: rgb(0x2c2d34),
    outline: rgb(0x2c2d34),
    outline_chat: rgb(0x2c2d34),
    outline_field: rgb(0x2c2d34),
    edge: rgb(0x0c0d0f),
    text: rgb(0xeef0f4),
    secondary: rgb(0xb5b8c1),
    muted: rgb(0x8e929d),
    faint: rgb(0x5c606a),
    accent: rgb(0xffbf47),
    accent_hover: rgb(0xffcd70),
    on_accent: rgb(0x1d1607),
    accent_soft: rgba(0xffbf4726),
    danger: rgb(0xf0545e),
    danger_hover: rgb(0xf46f77),
    on_danger: rgb(0x1d1607),
    mention_direct: rgb(0xf0545e),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x3ecf7e),
    loud: rgb(0xff8c42),
    link: rgb(0x64adf6),
    button_default: rgb(0x33343c),
    button_default_hover: rgb(0x3c3d46),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x4a4c56),
    tooltip: rgb(0x0b0c0e),
    avatar: rgb(0x6b7280),
};

/// Discord's own dark theme (Dark, `.theme-dark` with `.theme-darker` in its
/// web client's CSS) on Yapfast's surfaces, with blurple for the accent.
const BONFIRE: Theme = Theme {
    dark: true,
    rail: rgb(0x121214),
    sidebar: rgb(0x121214),
    panel: rgb(0x202024),
    chat: rgb(0x1a1a1e),
    stage: rgb(0x1a1a1e),
    raised: rgb(0x242429),
    field: rgb(0x202024),
    sunken: rgb(0x121214),
    hover: rgb(0x222225),
    active: rgb(0x2c2c30),
    row_hover: rgb(0x242428),
    line: rgb(0x38383f),
    outline: rgb(0x222225),
    outline_chat: rgb(0x29292d),
    outline_field: rgb(0x27282b),
    edge: rgb(0x303036),
    text: rgb(0xefeff1),
    secondary: rgb(0xabacb2),
    muted: rgb(0x96979e),
    faint: rgb(0x6c6f7c),
    accent: rgb(0x5865f2),
    accent_hover: rgb(0x4452bb),
    on_accent: rgb(0xffffff),
    accent_soft: rgba(0x5865f226),
    danger: rgb(0xd22d39),
    danger_hover: rgb(0xa9232e),
    on_danger: rgb(0xffffff),
    mention_direct: rgb(0xd22d39),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x23a55a),
    loud: rgb(0xf0b232),
    link: rgb(0x4d96ee),
    button_default: rgb(0x323237),
    button_default_hover: rgb(0x36363c),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x474851),
    tooltip: rgb(0x242429),
    avatar: rgb(0x5c5e66),
};

/// Catppuccin's darkest flavour, with mauve for the accent.
const CATPPUCCIN_MOCHA: Theme = Theme {
    dark: true,
    rail: rgb(0x11111b),
    sidebar: rgb(0x181825),
    panel: rgb(0x11111b),
    chat: rgb(0x1e1e2e),
    stage: rgb(0x1e1e2e),
    raised: rgb(0x313244),
    field: rgb(0x313244),
    sunken: rgb(0x11111b),
    hover: rgb(0x282839),
    active: rgb(0x45475a),
    row_hover: rgb(0x1a1a29),
    line: rgb(0x313244),
    outline: rgb(0x313244),
    outline_chat: rgb(0x313244),
    outline_field: rgb(0x313244),
    edge: rgb(0x11111b),
    text: rgb(0xcdd6f4),
    secondary: rgb(0xbac2de),
    muted: rgb(0x959bb4),
    faint: rgb(0x6c7086),
    accent: rgb(0xcba6f7),
    accent_hover: rgb(0xccb4f6),
    on_accent: rgb(0x11111b),
    accent_soft: rgba(0xcba6f726),
    danger: rgb(0xf38ba8),
    danger_hover: rgb(0xeba0ac),
    on_danger: rgb(0x11111b),
    mention_direct: rgb(0xf38ba8),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0xa6e3a1),
    loud: rgb(0xfab387),
    link: rgb(0x89b4fa),
    button_default: rgb(0x45475a),
    button_default_hover: rgb(0x585b70),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x585b70),
    tooltip: rgb(0x11111b),
    avatar: rgb(0x6c7086),
};

/// Catppuccin's light flavour, with mauve for the accent.
const CATPPUCCIN_LATTE: Theme = Theme {
    dark: false,
    rail: rgb(0xdce0e8),
    sidebar: rgb(0xe6e9ef),
    panel: rgb(0xdce0e8),
    chat: rgb(0xeff1f5),
    stage: rgb(0xeff1f5),
    raised: rgb(0xe6e9ef),
    field: rgb(0xdce0e8),
    sunken: rgb(0xdce0e8),
    hover: rgb(0xe0e4eb),
    active: rgb(0xccd0da),
    row_hover: rgb(0xeaedf2),
    line: rgb(0xccd0da),
    outline: rgb(0xccd0da),
    outline_chat: rgb(0xccd0da),
    outline_field: rgb(0xccd0da),
    edge: rgb(0xbcc0cc),
    text: rgb(0x4c4f69),
    secondary: rgb(0x5c5f77),
    muted: rgb(0x5c5f77),
    faint: rgb(0x8c8fa1),
    accent: rgb(0x8839ef),
    accent_hover: rgb(0x793ece),
    on_accent: rgb(0xeff1f5),
    accent_soft: rgba(0x8839ef26),
    danger: rgb(0xd20f39),
    danger_hover: rgb(0xb01f45),
    on_danger: rgb(0xeff1f5),
    mention_direct: rgb(0xd20f39),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x40a02b),
    loud: rgb(0xfe640b),
    link: rgb(0x1757d4),
    button_default: rgb(0xccd0da),
    button_default_hover: rgb(0xc3c7d2),
    overlay: rgb(0x000000),
    shimmer: rgba(0xffffff80),
    reply_spine: rgb(0xacb0be),
    tooltip: rgb(0xeff1f5),
    avatar: rgb(0x7c7f93),
};

/// Dracula, with purple for the accent.
const DRACULA: Theme = Theme {
    dark: true,
    rail: rgb(0x191a21),
    sidebar: rgb(0x21222c),
    panel: rgb(0x191a21),
    chat: rgb(0x282a36),
    stage: rgb(0x282a36),
    raised: rgb(0x343746),
    field: rgb(0x343746),
    sunken: rgb(0x191a21),
    hover: rgb(0x2e303e),
    active: rgb(0x44475a),
    row_hover: rgb(0x242631),
    line: rgb(0x343746),
    outline: rgb(0x343746),
    outline_chat: rgb(0x343746),
    outline_field: rgb(0x343746),
    edge: rgb(0x191a21),
    text: rgb(0xf8f8f2),
    secondary: rgb(0xcbd0db),
    muted: rgb(0x9ea8c3),
    faint: rgb(0x6272a4),
    accent: rgb(0xbd93f9),
    accent_hover: rgb(0xccacf7),
    on_accent: rgb(0x191a21),
    accent_soft: rgba(0xbd93f926),
    danger: rgb(0xff5555),
    danger_hover: rgb(0xfe7674),
    on_danger: rgb(0x191a21),
    mention_direct: rgb(0xff5555),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x50fa7b),
    loud: rgb(0xffb86c),
    link: rgb(0x8be9fd),
    button_default: rgb(0x44475a),
    button_default_hover: rgb(0x4e5674),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x44475a),
    tooltip: rgb(0x191a21),
    avatar: rgb(0x6272a4),
};

/// Nord's Polar Night and Snow Storm, with frost for the accent. Polar
/// Night has no shade below nord0, so the rail and sidebar darken it.
const NORD: Theme = Theme {
    dark: true,
    rail: rgb(0x242932),
    sidebar: rgb(0x292e39),
    panel: rgb(0x242932),
    chat: rgb(0x2e3440),
    stage: rgb(0x2e3440),
    raised: rgb(0x3b4252),
    field: rgb(0x3b4252),
    sunken: rgb(0x21252e),
    hover: rgb(0x343b49),
    active: rgb(0x434c5e),
    row_hover: rgb(0x2b313c),
    line: rgb(0x3b4252),
    outline: rgb(0x3b4252),
    outline_chat: rgb(0x3b4252),
    outline_field: rgb(0x3b4252),
    edge: rgb(0x1f232c),
    text: rgb(0xeceff4),
    secondary: rgb(0xd8dee9),
    muted: rgb(0xa8afbc),
    faint: rgb(0x616e88),
    accent: rgb(0x88c0d0),
    accent_hover: rgb(0xa6cedb),
    on_accent: rgb(0x2e3440),
    accent_soft: rgba(0x88c0d026),
    danger: rgb(0xbf616a),
    danger_hover: rgb(0xc6767f),
    on_danger: rgb(0x090b10),
    mention_direct: rgb(0xbf616a),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0xa3be8c),
    loud: rgb(0xd08770),
    link: rgb(0x96b1cc),
    button_default: rgb(0x434c5e),
    button_default_hover: rgb(0x4c566a),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x4c566a),
    tooltip: rgb(0x1f232c),
    avatar: rgb(0x616e88),
};

/// Gruvbox's dark palette at medium contrast, with orange for the accent.
const GRUVBOX_DARK: Theme = Theme {
    dark: true,
    rail: rgb(0x1d2021),
    sidebar: rgb(0x222424),
    panel: rgb(0x1d2021),
    chat: rgb(0x282828),
    stage: rgb(0x282828),
    raised: rgb(0x3c3836),
    field: rgb(0x32302f),
    sunken: rgb(0x171a1a),
    hover: rgb(0x32302f),
    active: rgb(0x504945),
    row_hover: rgb(0x222424),
    line: rgb(0x3c3836),
    outline: rgb(0x3c3836),
    outline_chat: rgb(0x3c3836),
    outline_field: rgb(0x3c3836),
    edge: rgb(0x141617),
    text: rgb(0xebdbb2),
    secondary: rgb(0xd5c4a1),
    muted: rgb(0xa89984),
    faint: rgb(0x7c6f64),
    accent: rgb(0xfe8019),
    accent_hover: rgb(0xfc9822),
    on_accent: rgb(0x1d2021),
    accent_soft: rgba(0xfe801926),
    danger: rgb(0xfb4934),
    danger_hover: rgb(0xfb6b51),
    on_danger: rgb(0x1d2021),
    mention_direct: rgb(0xfb4934),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0xb8bb26),
    loud: rgb(0xfabd2f),
    link: rgb(0x83a598),
    button_default: rgb(0x504945),
    button_default_hover: rgb(0x665c54),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x665c54),
    tooltip: rgb(0x141617),
    avatar: rgb(0x7c6f64),
};

/// Tokyo Night, the Night style, with blue for the accent.
const TOKYO_NIGHT: Theme = Theme {
    dark: true,
    rail: rgb(0x13131a),
    sidebar: rgb(0x16161e),
    panel: rgb(0x13131a),
    chat: rgb(0x1a1b26),
    stage: rgb(0x1a1b26),
    raised: rgb(0x1f2335),
    field: rgb(0x1f2335),
    sunken: rgb(0x121218),
    hover: rgb(0x1c1f2e),
    active: rgb(0x292e42),
    row_hover: rgb(0x181822),
    line: rgb(0x292e42),
    outline: rgb(0x292e42),
    outline_chat: rgb(0x292e42),
    outline_field: rgb(0x292e42),
    edge: rgb(0x0f0f15),
    text: rgb(0xc0caf5),
    secondary: rgb(0xa9b1d6),
    muted: rgb(0x858db5),
    faint: rgb(0x545c7e),
    accent: rgb(0x7aa2f7),
    accent_hover: rgb(0x80bafa),
    on_accent: rgb(0x16161e),
    accent_soft: rgba(0x7aa2f726),
    danger: rgb(0xf7768e),
    danger_hover: rgb(0xec87a3),
    on_danger: rgb(0x16161e),
    mention_direct: rgb(0xf7768e),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x9ece6a),
    loud: rgb(0xff9e64),
    link: rgb(0x7dcfff),
    button_default: rgb(0x292e42),
    button_default_hover: rgb(0x3b4261),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x3b4261),
    tooltip: rgb(0x0f0f15),
    avatar: rgb(0x565f89),
};

/// Rosé Pine's light variant, with rose for the accent.
const ROSE_PINE_DAWN: Theme = Theme {
    dark: false,
    rail: rgb(0xdfdad9),
    sidebar: rgb(0xf2e9e1),
    panel: rgb(0xdfdad9),
    chat: rgb(0xfaf4ed),
    stage: rgb(0xfaf4ed),
    raised: rgb(0xfffaf3),
    field: rgb(0xf2e9e1),
    sunken: rgb(0xf4ede8),
    hover: rgb(0xd2c9cd),
    active: rgb(0xdfdad9),
    row_hover: rgb(0xf4ede8),
    line: rgb(0xc8bec4),
    outline: rgb(0xc8bec4),
    outline_chat: rgb(0xc8bec4),
    outline_field: rgb(0xc8bec4),
    edge: rgb(0xcecacd),
    text: rgb(0x484365),
    secondary: rgb(0x615c78),
    muted: rgb(0x625d78),
    faint: rgb(0x9893a5),
    accent: rgb(0xd7827e),
    accent_hover: rgb(0xc9767c),
    on_accent: rgb(0x201c32),
    accent_soft: rgba(0xd7827e2e),
    danger: rgb(0xa6516c),
    danger_hover: rgb(0x9d5f7a),
    on_danger: rgb(0xfffaf3),
    mention_direct: rgb(0xa6516c),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x56949f),
    loud: rgb(0xea9d34),
    link: rgb(0x276780),
    button_default: rgb(0xc8c0c6),
    button_default_hover: rgb(0xc1b7c1),
    overlay: rgb(0x575279),
    shimmer: rgba(0xffffff99),
    reply_spine: rgb(0xcecacd),
    tooltip: rgb(0xfffaf3),
    avatar: rgb(0x9893a5),
};

/// Yapfast's own: cherry blossom on rice paper, pink on a pale pink ground.
const SAKURA: Theme = Theme {
    dark: false,
    rail: rgb(0xf6dbe5),
    sidebar: rgb(0xfcecf2),
    panel: rgb(0xf6dbe5),
    chat: rgb(0xfff8fb),
    stage: rgb(0xfff8fb),
    raised: rgb(0xfbe9f0),
    field: rgb(0xfbe5ee),
    sunken: rgb(0xf8e1ea),
    hover: rgb(0xedcad9),
    active: rgb(0xf2d1de),
    row_hover: rgb(0xfdf1f6),
    line: rgb(0xdcb6c7),
    outline: rgb(0xdcb6c7),
    outline_chat: rgb(0xdcb6c7),
    outline_field: rgb(0xdcb6c7),
    edge: rgb(0xe9c6d3),
    text: rgb(0x4a3541),
    secondary: rgb(0x6d5361),
    muted: rgb(0x79596a),
    faint: rgb(0xa8899a),
    accent: rgb(0xd5588a),
    accent_hover: rgb(0xcf5686),
    on_accent: rgb(0x12070d),
    accent_soft: rgba(0xd5588a24),
    danger: rgb(0xd2404f),
    danger_hover: rgb(0xbd3242),
    on_danger: rgb(0xffffff),
    mention_direct: rgb(0xd2404f),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x2f9e6e),
    loud: rgb(0xee8a45),
    link: rgb(0x6354c1),
    button_default: rgb(0xe3bacb),
    button_default_hover: rgb(0xd5a8bd),
    overlay: rgb(0x6b2d4a),
    shimmer: rgba(0xffffffa0),
    reply_spine: rgb(0xe2bccb),
    tooltip: rgb(0xffffff),
    avatar: rgb(0xc08aa2),
};

/// Catppuccin Frappé on Yapfast's surfaces.
const CATPPUCCIN_FRAPPE: Theme = Theme {
    dark: true,
    rail: rgb(0x232634),
    sidebar: rgb(0x292c3c),
    panel: rgb(0x232634),
    chat: rgb(0x303446),
    stage: rgb(0x303446),
    raised: rgb(0x414559),
    field: rgb(0x414559),
    sunken: rgb(0x232634),
    hover: rgb(0x3d4255),
    active: rgb(0x51576d),
    row_hover: rgb(0x2d3041),
    line: rgb(0x414559),
    edge: rgb(0x626880),
    outline: rgb(0x414559),
    outline_chat: rgb(0x414559),
    outline_field: rgb(0x414559),
    text: rgb(0xd0d9f8),
    secondary: rgb(0xb5bfe2),
    muted: rgb(0xaeb7d9),
    faint: rgb(0x838ba7),
    accent: rgb(0xca9ee6),
    accent_hover: rgb(0xd8b4ec),
    on_accent: rgb(0x232634),
    accent_soft: rgba(0xca9ee626),
    danger: rgb(0xe78284),
    danger_hover: rgb(0xea999c),
    on_danger: rgb(0x232634),
    mention_direct: rgb(0xe78284),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0xa6d189),
    loud: rgb(0xef9f76),
    link: rgb(0x98b3f0),
    button_default: rgb(0x51576d),
    button_default_hover: rgb(0x575d74),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x626880),
    tooltip: rgb(0x232634),
    avatar: rgb(0x838ba7),
};

/// Catppuccin Macchiato on Yapfast's surfaces.
const CATPPUCCIN_MACCHIATO: Theme = Theme {
    dark: true,
    rail: rgb(0x181926),
    sidebar: rgb(0x1e2030),
    panel: rgb(0x181926),
    chat: rgb(0x24273a),
    stage: rgb(0x24273a),
    raised: rgb(0x363a4f),
    field: rgb(0x363a4f),
    sunken: rgb(0x181926),
    hover: rgb(0x34374a),
    active: rgb(0x494d64),
    row_hover: rgb(0x212435),
    line: rgb(0x363a4f),
    edge: rgb(0x5b6078),
    outline: rgb(0x363a4f),
    outline_chat: rgb(0x363a4f),
    outline_field: rgb(0x363a4f),
    text: rgb(0xcad3f5),
    secondary: rgb(0xb8c0e0),
    muted: rgb(0xa5adcb),
    faint: rgb(0x8087a2),
    accent: rgb(0xc6a0f6),
    accent_hover: rgb(0xd3b3fa),
    on_accent: rgb(0x181926),
    accent_soft: rgba(0xc6a0f626),
    danger: rgb(0xed8796),
    danger_hover: rgb(0xee99a0),
    on_danger: rgb(0x181926),
    mention_direct: rgb(0xed8796),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0xa6da95),
    loud: rgb(0xf5a97f),
    link: rgb(0x8aadf4),
    button_default: rgb(0x494d64),
    button_default_hover: rgb(0x55596e),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x5b6078),
    tooltip: rgb(0x181926),
    avatar: rgb(0x8087a2),
};

/// Solarized Dark on Yapfast's surfaces.
const SOLARIZED_DARK: Theme = Theme {
    dark: true,
    rail: rgb(0x001f27),
    sidebar: rgb(0x002530),
    panel: rgb(0x001f27),
    chat: rgb(0x002b36),
    stage: rgb(0x002b36),
    raised: rgb(0x073642),
    field: rgb(0x073642),
    sunken: rgb(0x001f27),
    hover: rgb(0x0b3642),
    active: rgb(0x154653),
    row_hover: rgb(0x002833),
    line: rgb(0x073642),
    edge: rgb(0x285965),
    outline: rgb(0x073642),
    outline_chat: rgb(0x073642),
    outline_field: rgb(0x073642),
    text: rgb(0xeee8d5),
    secondary: rgb(0xa8b5b3),
    muted: rgb(0x99a8a9),
    faint: rgb(0x72898e),
    accent: rgb(0x2aa198),
    accent_hover: rgb(0x43b2a9),
    on_accent: rgb(0x00191f),
    accent_soft: rgba(0x2aa19826),
    danger: rgb(0xe0413c),
    danger_hover: rgb(0xea5c55),
    on_danger: rgb(0x100405),
    mention_direct: rgb(0xe0413c),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x859900),
    loud: rgb(0xb58900),
    link: rgb(0x64b5e9),
    button_default: rgb(0x154653),
    button_default_hover: rgb(0x285965),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x285965),
    tooltip: rgb(0x001f27),
    avatar: rgb(0x72898e),
};

/// One Dark on Yapfast's surfaces.
const ONE_DARK: Theme = Theme {
    dark: true,
    rail: rgb(0x1b1e24),
    sidebar: rgb(0x21252b),
    panel: rgb(0x1b1e24),
    chat: rgb(0x282c34),
    stage: rgb(0x282c34),
    raised: rgb(0x313640),
    field: rgb(0x313640),
    sunken: rgb(0x1b1e24),
    hover: rgb(0x2e333b),
    active: rgb(0x3a404b),
    row_hover: rgb(0x252930),
    line: rgb(0x313640),
    edge: rgb(0x495162),
    outline: rgb(0x313640),
    outline_chat: rgb(0x313640),
    outline_field: rgb(0x313640),
    text: rgb(0xb6bdc9),
    secondary: rgb(0xa4acba),
    muted: rgb(0x9ca5b4),
    faint: rgb(0x727c8f),
    accent: rgb(0x61afef),
    accent_hover: rgb(0x7dbff2),
    on_accent: rgb(0x171c23),
    accent_soft: rgba(0x61afef26),
    danger: rgb(0xe06c75),
    danger_hover: rgb(0xea8289),
    on_danger: rgb(0x171015),
    mention_direct: rgb(0xe06c75),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x98c379),
    loud: rgb(0xd19a66),
    link: rgb(0x56b6c2),
    button_default: rgb(0x3a404b),
    button_default_hover: rgb(0x434a58),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x495162),
    tooltip: rgb(0x1b1e24),
    avatar: rgb(0x727c8f),
};

/// Discord's classic charcoal appearance on Yapfast's surfaces.
const GRAPHITE: Theme = Theme {
    dark: true,
    rail: rgb(0x1e1f22),
    sidebar: rgb(0x2b2d31),
    panel: rgb(0x1e1f22),
    chat: rgb(0x313338),
    stage: rgb(0x313338),
    raised: rgb(0x383a40),
    field: rgb(0x383a40),
    sunken: rgb(0x1e1f22),
    hover: rgb(0x36383d),
    active: rgb(0x404249),
    row_hover: rgb(0x2e3035),
    line: rgb(0x383a40),
    edge: rgb(0x4e5058),
    outline: rgb(0x383a40),
    outline_chat: rgb(0x383a40),
    outline_field: rgb(0x383a40),
    text: rgb(0xf2f3f5),
    secondary: rgb(0xdbdee1),
    muted: rgb(0xb5bac1),
    faint: rgb(0x878b94),
    accent: rgb(0x5865f2),
    accent_hover: rgb(0x4752c4),
    on_accent: rgb(0xffffff),
    accent_soft: rgba(0x5865f226),
    danger: rgb(0xda373c),
    danger_hover: rgb(0xbb3035),
    on_danger: rgb(0xffffff),
    mention_direct: rgb(0xda373c),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x23a55a),
    loud: rgb(0xf0b232),
    link: rgb(0x58b9ff),
    button_default: rgb(0x404249),
    button_default_hover: rgb(0x4e5058),
    overlay: rgb(0xffffff),
    shimmer: rgba(0xffffff10),
    reply_spine: rgb(0x4e5058),
    tooltip: rgb(0x1e1f22),
    avatar: rgb(0x878b94),
};

/// Near-black surfaces with the blurple accent and status colours of Graphite.
const VOID: Theme = Theme {
    rail: rgb(0x080809),
    sidebar: rgb(0x101012),
    panel: rgb(0x0c0c0e),
    chat: rgb(0x141416),
    stage: rgb(0x141416),
    raised: rgb(0x1d1d20),
    field: rgb(0x1b1b1e),
    sunken: rgb(0x080809),
    hover: rgb(0x1a1a1d),
    active: rgb(0x26262a),
    row_hover: rgb(0x171719),
    line: rgb(0x2d2d32),
    edge: rgb(0x070708),
    outline: rgb(0x2d2d32),
    outline_chat: rgb(0x2d2d32),
    outline_field: rgb(0x2d2d32),
    button_default: rgb(0x26262a),
    button_default_hover: rgb(0x333338),
    reply_spine: rgb(0x47474f),
    tooltip: rgb(0x1d1d20),
    ..GRAPHITE
};

/// Solarized Light on Yapfast's surfaces.
const SOLARIZED_LIGHT: Theme = Theme {
    dark: false,
    rail: rgb(0xe6dfca),
    sidebar: rgb(0xeee8d5),
    panel: rgb(0xe6dfca),
    chat: rgb(0xfdf6e3),
    stage: rgb(0xfdf6e3),
    raised: rgb(0xf6efdc),
    field: rgb(0xeee8d5),
    sunken: rgb(0xe6dfca),
    hover: rgb(0xd9cdb1),
    active: rgb(0xdfd7be),
    row_hover: rgb(0xf6efdc),
    line: rgb(0xc6b99a),
    edge: rgb(0xcec4a8),
    outline: rgb(0xc6b99a),
    outline_chat: rgb(0xc6b99a),
    outline_field: rgb(0xc6b99a),
    text: rgb(0x073642),
    secondary: rgb(0x435a62),
    muted: rgb(0x4d6269),
    faint: rgb(0x717a73),
    accent: rgb(0x006e69),
    accent_hover: rgb(0x005c59),
    on_accent: rgb(0xfdf6e3),
    accent_soft: rgba(0x006e692e),
    danger: rgb(0xb62e2b),
    danger_hover: rgb(0x9c2523),
    on_danger: rgb(0xfdf6e3),
    mention_direct: rgb(0xb62e2b),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x657600),
    loud: rgb(0x9e6700),
    link: rgb(0x10669d),
    button_default: rgb(0xcec1a3),
    button_default_hover: rgb(0xbeaf8a),
    overlay: rgb(0x000000),
    shimmer: rgba(0xffffff80),
    reply_spine: rgb(0xcec4a8),
    tooltip: rgb(0xfdf6e3),
    avatar: rgb(0x717a73),
};

/// One Light on Yapfast's surfaces.
const ONE_LIGHT: Theme = Theme {
    dark: false,
    rail: rgb(0xe5e5e6),
    sidebar: rgb(0xefefef),
    panel: rgb(0xe5e5e6),
    chat: rgb(0xfafafa),
    stage: rgb(0xfafafa),
    raised: rgb(0xf3f3f4),
    field: rgb(0xefefef),
    sunken: rgb(0xe5e5e6),
    hover: rgb(0xd6d7dd),
    active: rgb(0xe3e3e5),
    row_hover: rgb(0xf5f5f5),
    line: rgb(0xc6c8cf),
    edge: rgb(0xd3d3d6),
    outline: rgb(0xc6c8cf),
    outline_chat: rgb(0xc6c8cf),
    outline_field: rgb(0xc6c8cf),
    text: rgb(0x383a42),
    secondary: rgb(0x565961),
    muted: rgb(0x5d6069),
    faint: rgb(0x777983),
    accent: rgb(0x315bca),
    accent_hover: rgb(0x284eae),
    on_accent: rgb(0xffffff),
    accent_soft: rgba(0x315bca2e),
    danger: rgb(0xb52245),
    danger_hover: rgb(0x991c3a),
    on_danger: rgb(0xffffff),
    mention_direct: rgb(0xb52245),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x397839),
    loud: rgb(0x986801),
    link: rgb(0x245ab5),
    button_default: rgb(0xc9cbd2),
    button_default_hover: rgb(0xb8bbc5),
    overlay: rgb(0x000000),
    shimmer: rgba(0xffffff80),
    reply_spine: rgb(0xd3d3d6),
    tooltip: rgb(0xfafafa),
    avatar: rgb(0x777983),
};

/// Discord's light appearance on Yapfast's surfaces.
const LAVENDER: Theme = Theme {
    dark: false,
    rail: rgb(0xe3e5e8),
    sidebar: rgb(0xf2f3f5),
    panel: rgb(0xe3e5e8),
    chat: rgb(0xffffff),
    stage: rgb(0xffffff),
    raised: rgb(0xf5f6f7),
    field: rgb(0xf2f3f5),
    sunken: rgb(0xe3e5e8),
    hover: rgb(0xd3d7df),
    active: rgb(0xe3e5e8),
    row_hover: rgb(0xf9f9fa),
    line: rgb(0xc4c8d2),
    edge: rgb(0xd4d7dc),
    outline: rgb(0xc4c8d2),
    outline_chat: rgb(0xc4c8d2),
    outline_field: rgb(0xc4c8d2),
    text: rgb(0x313338),
    secondary: rgb(0x45474d),
    muted: rgb(0x565b66),
    faint: rgb(0x747984),
    accent: rgb(0x4752c4),
    accent_hover: rgb(0x3c45a5),
    on_accent: rgb(0xffffff),
    accent_soft: rgba(0x4752c42e),
    danger: rgb(0xc62c31),
    danger_hover: rgb(0xa82228),
    on_danger: rgb(0xffffff),
    mention_direct: rgb(0xc62c31),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x187d46),
    loud: rgb(0x986100),
    link: rgb(0x0069b5),
    button_default: rgb(0xc6cad5),
    button_default_hover: rgb(0xb6bdcd),
    overlay: rgb(0x000000),
    shimmer: rgba(0xffffff80),
    reply_spine: rgb(0xd4d7dc),
    tooltip: rgb(0xffffff),
    avatar: rgb(0x747984),
};

/// Gruvbox's light palette at medium contrast, with an orange accent.
const GRUVBOX_LIGHT: Theme = Theme {
    dark: false,
    rail: rgb(0xebdbb2),
    sidebar: rgb(0xf2e5bc),
    panel: rgb(0xebdbb2),
    chat: rgb(0xfbf1c7),
    stage: rgb(0xfbf1c7),
    raised: rgb(0xf9f5d7),
    field: rgb(0xf2e5bc),
    sunken: rgb(0xebdbb2),
    hover: rgb(0xe2d2a7),
    active: rgb(0xd5c4a1),
    row_hover: rgb(0xf6ebc0),
    line: rgb(0xc4b18e),
    edge: rgb(0xa89984),
    outline: rgb(0xc4b18e),
    outline_chat: rgb(0xc4b18e),
    outline_field: rgb(0xc4b18e),
    text: rgb(0x3c3836),
    secondary: rgb(0x504945),
    muted: rgb(0x665c54),
    faint: rgb(0x7c6f64),
    accent: rgb(0xaf3a03),
    accent_hover: rgb(0x963504),
    on_accent: rgb(0xfbf1c7),
    accent_soft: rgba(0xaf3a032e),
    danger: rgb(0x9d0006),
    danger_hover: rgb(0x850006),
    on_danger: rgb(0xfbf1c7),
    mention_direct: rgb(0x9d0006),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x79740e),
    loud: rgb(0x8f3f09),
    link: rgb(0x076678),
    button_default: rgb(0xd5c4a1),
    button_default_hover: rgb(0xcab893),
    overlay: rgb(0x000000),
    shimmer: rgba(0xffffff80),
    reply_spine: rgb(0xa89984),
    tooltip: rgb(0xf9f5d7),
    avatar: rgb(0x7c6f64),
};

/// Tokyo Night Light on Yapfast's surfaces, with a blue accent.
const TOKYO_DAY: Theme = Theme {
    dark: false,
    rail: rgb(0xd5d8e2),
    sidebar: rgb(0xdfe1e9),
    panel: rgb(0xd5d8e2),
    chat: rgb(0xe6e7ed),
    stage: rgb(0xe6e7ed),
    raised: rgb(0xeff0f5),
    field: rgb(0xdfe1e9),
    sunken: rgb(0xd5d8e2),
    hover: rgb(0xcbcfdd),
    active: rgb(0xbfc5d6),
    row_hover: rgb(0xe3e5ec),
    line: rgb(0xb5bdcf),
    edge: rgb(0xa1abc2),
    outline: rgb(0xb5bdcf),
    outline_chat: rgb(0xb5bdcf),
    outline_field: rgb(0xb5bdcf),
    text: rgb(0x343b58),
    secondary: rgb(0x40475e),
    muted: rgb(0x525a73),
    faint: rgb(0x666e86),
    accent: rgb(0x2959aa),
    accent_hover: rgb(0x234b92),
    on_accent: rgb(0xffffff),
    accent_soft: rgba(0x2959aa2e),
    danger: rgb(0x8c4351),
    danger_hover: rgb(0x763844),
    on_danger: rgb(0xffffff),
    mention_direct: rgb(0x8c4351),
    mention_everyone: MENTION_EVERYONE,
    mention_role: MENTION_ROLE,
    mention_low: MENTION_LOW,
    on_mention: ON_MENTION,
    live: rgb(0x385f0d),
    loud: rgb(0x965027),
    link: rgb(0x0f4b6e),
    button_default: rgb(0xbfc5d6),
    button_default_hover: rgb(0xb1b9cc),
    overlay: rgb(0x000000),
    shimmer: rgba(0xffffff80),
    reply_spine: rgb(0xa1abc2),
    tooltip: rgb(0xeff0f5),
    avatar: rgb(0x666e86),
};

impl Theme {
    /// Whether it's Bonfire, or a theme of the person's own made from it:
    /// dark, with Bonfire's link colour. Bonfire draws a few things in
    /// Discord's measured inks rather than its palette's.
    pub fn bonfire(&self) -> bool {
        self.dark && self.link.rgb_part() == BONFIRE.link.rgb_part()
    }

    /// The colour of a mention without one of its own: the link colour,
    /// but Bonfire draws a mention's text as Discord's dark theme does, a
    /// light blurple.
    pub fn mention(&self) -> Colour {
        if self.bonfire() {
            rgb(0xc9cdfb)
        } else {
            self.link
        }
    }
}

/// A theme Yapfast comes with: the id a layout stores and the name Appearance
/// shows.
pub struct BuiltIn {
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub theme: Theme,
}

pub const YAP_BUILT_IN: BuiltIn = BuiltIn {
    id: "yap",
    name: "Yap",
    family: "Yapfast",
    theme: YAP,
};

/// The built-in themes, ordered by family and then by display name, with Yap first.
/// See docs/themes.md for palette credits.
pub const BUILT_IN: [BuiltIn; 21] = [
    YAP_BUILT_IN,
    BuiltIn {
        id: "bonfire",
        name: "Bonfire",
        family: "Yapfast",
        theme: BONFIRE,
    },
    BuiltIn {
        id: "graphite",
        name: "Graphite",
        family: "Yapfast",
        theme: GRAPHITE,
    },
    BuiltIn {
        id: "lavender",
        name: "Lavender",
        family: "Yapfast",
        theme: LAVENDER,
    },
    BuiltIn {
        id: "sakura",
        name: "Sakura",
        family: "Yapfast",
        theme: SAKURA,
    },
    BuiltIn {
        id: "void",
        name: "Void",
        family: "Yapfast",
        theme: VOID,
    },
    BuiltIn {
        id: "catppuccin-frappe",
        name: "Catppuccin Frappé",
        family: "Catppuccin",
        theme: CATPPUCCIN_FRAPPE,
    },
    BuiltIn {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        family: "Catppuccin",
        theme: CATPPUCCIN_LATTE,
    },
    BuiltIn {
        id: "catppuccin-macchiato",
        name: "Catppuccin Macchiato",
        family: "Catppuccin",
        theme: CATPPUCCIN_MACCHIATO,
    },
    BuiltIn {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        family: "Catppuccin",
        theme: CATPPUCCIN_MOCHA,
    },
    BuiltIn {
        id: "dracula",
        name: "Dracula",
        family: "Classic palettes",
        theme: DRACULA,
    },
    BuiltIn {
        id: "gruvbox-dark",
        name: "Gruvbox Dark",
        family: "Classic palettes",
        theme: GRUVBOX_DARK,
    },
    BuiltIn {
        id: "gruvbox-light",
        name: "Gruvbox Light",
        family: "Classic palettes",
        theme: GRUVBOX_LIGHT,
    },
    BuiltIn {
        id: "nord",
        name: "Nord",
        family: "Classic palettes",
        theme: NORD,
    },
    BuiltIn {
        id: "one-dark",
        name: "One Dark",
        family: "Classic palettes",
        theme: ONE_DARK,
    },
    BuiltIn {
        id: "one-light",
        name: "One Light",
        family: "Classic palettes",
        theme: ONE_LIGHT,
    },
    BuiltIn {
        id: "rose-pine-dawn",
        name: "Rosé Pine Dawn",
        family: "Classic palettes",
        theme: ROSE_PINE_DAWN,
    },
    BuiltIn {
        id: "solarized-dark",
        name: "Solarized Dark",
        family: "Classic palettes",
        theme: SOLARIZED_DARK,
    },
    BuiltIn {
        id: "solarized-light",
        name: "Solarized Light",
        family: "Classic palettes",
        theme: SOLARIZED_LIGHT,
    },
    BuiltIn {
        id: "tokyo-day",
        name: "Tokyo Day",
        family: "Classic palettes",
        theme: TOKYO_DAY,
    },
    BuiltIn {
        id: "tokyo-night",
        name: "Tokyo Night",
        family: "Classic palettes",
        theme: TOKYO_NIGHT,
    },
];

pub fn find(id: &str) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|theme| theme.id == id)
}

/// A theme Appearance offers, built in or the person's own, its id, and
/// the parts it colours on its own (none for a built-in one).
pub fn lookup<'a>(id: &str, custom: &'a [Custom]) -> Option<(&'a str, Theme, Parts)> {
    find(id)
        .map(|built_in| (built_in.id, built_in.theme, Parts::default()))
        .or_else(|| {
            custom
                .iter()
                .find(|custom| custom.id == id)
                .map(|custom| (custom.id.as_str(), custom.theme, custom.parts))
        })
}

/// The theme a layout chose, its id and its own parts: Yap when it chose
/// none, or one this version doesn't have or the person deleted.
pub fn chosen<'a>(id: Option<&str>, custom: &'a [Custom]) -> (&'a str, Theme, Parts) {
    id.and_then(|id| lookup(id, custom))
        .unwrap_or((YAP_BUILT_IN.id, YAP, Parts::default()))
}

/// A colour's name as `layout.json` has it.
pub fn token(name: &str) -> String {
    name.replace('_', "-")
}

/// Where a colour named as `layout.json` has it is in [`Theme::colour`].
pub fn token_index(token: &str) -> Option<usize> {
    Theme::TOKENS.iter().position(|known| *known == token)
}

impl Theme {
    /// A colour by its name as `layout.json` has it, such as `row-hover`.
    pub fn by_token(&self, token: &str) -> Option<Colour> {
        self.colour(token_index(token)?)
    }
}

/// A colour written `#rgb`, `#rrggbb` or `#rrggbbaa`.
pub fn parse(text: &str) -> Option<Colour> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        3 => {
            let nibble = |shift: u32| ((value >> shift) & 0xf) * 0x11;
            Some(rgb((nibble(8) << 16) | (nibble(4) << 8) | nibble(0)))
        }
        6 => Some(rgb(value)),
        8 => Some(rgba(value)),
        _ => None,
    }
}

/// A colour as `#rrggbb`, or `#rrggbbaa` when it isn't opaque.
pub fn hex(colour: Colour) -> String {
    let rgb = colour.rgb_part();
    match colour.alpha() {
        0xff => format!("#{rgb:06x}"),
        alpha => format!("#{rgb:06x}{alpha:02x}"),
    }
}

/// Parts of the window a custom theme can colour apart from the rest, by the
/// names a theme package gives the same parts: `pill`, the pills beside the
/// rail's tiles (a package's colour of that name), and `header`, the ground of
/// the conversation's header row (a package's `header` surface). Each follows
/// one of the theme's colours until it's set, as a package's extra colours
/// follow theirs: the pill the text, the header the chat. Unset, the window
/// draws them as it does for a built-in theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub pill: Option<Colour>,
    pub header: Option<Colour>,
}

impl Parts {
    /// Each part's name as `layout.json` writes it, in the order of
    /// [`Self::own`].
    pub const TOKENS: [&str; 2] = ["pill", "header"];

    /// The colour of the theme each part follows until it's set, in the
    /// order of [`Self::TOKENS`].
    pub const FOLLOWS: [&str; 2] = ["text", "chat"];

    /// Part `index`'s own colour, if the theme sets one.
    pub fn own(&self, index: usize) -> Option<Option<Colour>> {
        [self.pill, self.header].get(index).copied()
    }

    pub fn own_mut(&mut self, index: usize) -> Option<&mut Option<Colour>> {
        [&mut self.pill, &mut self.header].into_iter().nth(index)
    }

    /// The colour part `index` shows on `theme`: its own, else the colour
    /// it follows.
    pub fn shown(&self, index: usize, theme: &Theme) -> Option<Colour> {
        self.own(index)?
            .or_else(|| theme.by_token(Self::FOLLOWS[index]))
    }
}

/// One of the person's own themes, as a layout keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Custom {
    /// `custom:` and a number: no built-in id has a colon. See [`tidy`].
    pub id: String,
    pub name: String,
    /// The built-in theme it began as a copy of, whose colours stand in for
    /// any it doesn't name, such as one added since it was saved.
    pub base: &'static str,
    pub theme: Theme,
    /// The parts it colours on its own; the rest follow its colours.
    pub parts: Parts,
    /// What the Slint theme creator was told. Keeping it here is required
    /// even before iced exposes every creator control: rewriting
    /// `custom_themes` must never discard an existing creator draft.
    pub creator: Option<crate::themes::creator::Spec>,
    /// The theme's package folder beyond its colours, relative to the data
    /// folder or absolute. Iced preserves the link even where it does not
    /// yet edit the package layers in that folder.
    pub folder: Option<String>,
}

/// A custom theme in `layout.json`: each colour as text, by its name as
/// [`token`] gives it.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Stored {
    id: String,
    name: String,
    base: String,
    dark: Option<bool>,
    colours: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    creator: Option<crate::themes::creator::Spec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
}

/// A theme's base, colours and parts as a stored or shared file names them:
/// the base's colours with `dark` and each colour that is one laid over them.
/// A part the file doesn't name follows the theme's own colour, not the
/// base's, so a theme saved before the part existed looks as it did. Also
/// counts the colours Yapfast knows whose text isn't a colour, which keep the
/// base's.
fn assemble(
    base: &str,
    dark: Option<bool>,
    colours: &std::collections::BTreeMap<String, String>,
) -> (&'static str, Theme, Parts, usize) {
    let base = find(base).unwrap_or(&YAP_BUILT_IN);
    let mut theme = base.theme;
    theme.dark = dark.unwrap_or(theme.dark);
    let mut parts = Parts::default();
    let mut skipped = 0;
    for (token, text) in colours {
        let part = Parts::TOKENS.iter().position(|part| part == token);
        let Some(index) = token_index(token).or(part) else {
            continue;
        };
        let Some(colour) = parse(text) else {
            skipped += 1;
            continue;
        };
        if token_index(token).is_some() {
            if let Some(slot) = theme.colour_mut(index) {
                *slot = colour;
            }
        } else if let Some(slot) = parts.own_mut(index) {
            *slot = Some(colour);
        }
    }
    (base.id, theme, parts, skipped)
}

/// Every colour of a theme as text, by its name as [`token`] gives it, and
/// each part it colours on its own by its name in [`Parts::TOKENS`].
fn written(theme: &Theme, parts: &Parts) -> std::collections::BTreeMap<String, String> {
    let colours = Theme::NAMES
        .iter()
        .enumerate()
        .filter_map(|(index, name)| Some((token(name), hex(theme.colour(index)?))));
    let own = Parts::TOKENS
        .iter()
        .enumerate()
        .filter_map(|(index, part)| Some(((*part).to_owned(), hex(parts.own(index)??))));
    colours.chain(own).collect()
}

impl From<Stored> for Custom {
    fn from(stored: Stored) -> Self {
        let (base, theme, parts, _) = assemble(&stored.base, stored.dark, &stored.colours);
        Self {
            id: stored.id,
            name: stored.name,
            base,
            theme,
            parts,
            creator: stored.creator,
            folder: stored.folder.filter(|folder| !folder.trim().is_empty()),
        }
    }
}

impl From<&Custom> for Stored {
    fn from(custom: &Custom) -> Self {
        Self {
            id: custom.id.clone(),
            name: custom.name.clone(),
            base: custom.base.to_owned(),
            dark: Some(custom.theme.dark),
            colours: written(&custom.theme, &custom.parts),
            creator: custom.creator.clone(),
            folder: custom.folder.clone(),
        }
    }
}

impl serde::Serialize for Custom {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Stored::from(self).serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Custom {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Stored::deserialize(deserializer).map(Self::from)
    }
}

/// What a theme file says in its `format`, so that a file of anything else
/// is turned away.
const FILE_FORMAT: &str = "yapfast-theme";

/// The version of the file, which grows only for a change an older Yapfast
/// would read wrongly; a colour added later needs none, as a missing one
/// takes the base's.
const FILE_VERSION: u32 = 1;

/// The most a theme file may hold. One holds about 2 KiB.
pub const FILE_LIMIT: u64 = 64 * 1024;

/// The longest name a theme taken from a file keeps, in characters.
const NAME_LIMIT: usize = 48;

/// A theme as shared in a file: the same fields as `layout.json` keeps, but
/// no id, which is the reader's to give, and the format and version first.
#[derive(serde::Serialize, serde::Deserialize)]
struct Shared {
    format: String,
    version: u32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    base: String,
    #[serde(default)]
    dark: Option<bool>,
    #[serde(default)]
    colours: std::collections::BTreeMap<String, String>,
}

/// A theme read from a file, ready to be kept among the person's own.
#[derive(Debug, PartialEq)]
pub struct Imported {
    pub name: String,
    pub base: &'static str,
    pub theme: Theme,
    /// The parts the file colours on its own; the rest follow its colours.
    pub parts: Parts,
    /// Colours of the file whose text wasn't a colour, which keep the base's.
    pub skipped: usize,
}

/// Why a file isn't taken as a theme, in words for the person.
#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    TooLarge,
    NotATheme,
    Newer,
    Empty,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "That is too large to be a theme.",
            Self::NotATheme => "That is not a Yapfast theme.",
            Self::Newer => "That theme was made by a newer Yapfast. Update to use it.",
            Self::Empty => "That theme names no colours Yapfast knows.",
        })
    }
}

/// A theme as the text of a file to share, indented so that people can read
/// and edit it.
pub fn export(name: &str, base: &str, theme: &Theme, parts: &Parts) -> String {
    let shared = Shared {
        format: FILE_FORMAT.into(),
        version: FILE_VERSION,
        name: name.into(),
        base: base.into(),
        dark: Some(theme.dark),
        colours: written(theme, parts),
    };
    let mut text = serde_json::to_string_pretty(&shared).expect("a theme serializes");
    text.push('\n');
    text
}

/// Reads a theme file. A name or colour it doesn't know is left out, and a
/// colour it lacks takes the base's, as in `layout.json`, so that a file
/// from another version of Yapfast loads.
pub fn import(bytes: &[u8]) -> Result<Imported, ImportError> {
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(ImportError::TooLarge);
    }
    let shared: Shared = serde_json::from_slice(bytes).map_err(|_| ImportError::NotATheme)?;
    if shared.format != FILE_FORMAT {
        return Err(ImportError::NotATheme);
    }
    if shared.version > FILE_VERSION {
        return Err(ImportError::Newer);
    }
    if !shared
        .colours
        .keys()
        .any(|token| token_index(token).is_some())
    {
        return Err(ImportError::Empty);
    }
    let (base, theme, parts, skipped) = assemble(&shared.base, shared.dark, &shared.colours);
    Ok(Imported {
        name: clean_name(&shared.name),
        base,
        theme,
        parts,
        skipped,
    })
}

/// A name from a file, without control characters or more than a card can
/// show; "Imported theme" when nothing is left.
fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_LIMIT)
        .collect();
    match name.trim() {
        "" => "Imported theme".into(),
        name => name.into(),
    }
}

/// A name for a theme file to save as: the theme's name with what a file name
/// shouldn't hold swapped for `-`, then `.yapfast-theme.json`.
pub fn file_name(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    match stem.trim().trim_matches('-') {
        "" => "theme.yapfast-theme.json".into(),
        stem => format!("{stem}.yapfast-theme.json"),
    }
}

/// The number in a custom theme's id, if it's one Yapfast gives.
fn custom_number(id: &str) -> Option<u32> {
    id.strip_prefix("custom:")?.parse().ok()
}

/// An id for a new custom theme, after those there are.
pub fn new_id(custom: &[Custom]) -> String {
    let last = custom
        .iter()
        .filter_map(|custom| custom_number(&custom.id))
        .max()
        .unwrap_or(0);
    format!("custom:{}", last + 1)
}

/// Gives a new id to each custom theme from `layout.json` whose id Yapfast
/// wouldn't have given, or that another has, so that ids stay apart from
/// the built-in ones and from each other.
pub fn tidy(custom: &mut [Custom]) {
    let mut seen = std::collections::HashSet::new();
    let unfit: Vec<usize> = (0..custom.len())
        .filter(|&index| {
            custom_number(&custom[index].id).is_none() || !seen.insert(custom[index].id.clone())
        })
        .collect();
    for index in unfit {
        custom[index].id = new_id(custom);
    }
}

/// A theme a new one can start as.
pub struct Start<'a> {
    pub id: &'a str,
    /// The built-in theme it is or began as.
    pub base: &'static str,
    pub name: &'a str,
    pub theme: Theme,
    pub parts: Parts,
}

/// What a new theme can start as: every theme Appearance offers, in its
/// order.
pub fn starts(custom: &[Custom]) -> impl Iterator<Item = Start<'_>> {
    BUILT_IN
        .iter()
        .map(|built_in| Start {
            id: built_in.id,
            base: built_in.id,
            name: built_in.name,
            theme: built_in.theme,
            parts: Parts::default(),
        })
        .chain(custom.iter().map(|custom| Start {
            id: &custom.id,
            base: custom.base,
            name: &custom.name,
            theme: custom.theme,
            parts: custom.parts,
        }))
}

/// Plugins' colours over whichever theme is chosen, and whether a dialog
/// no plugin may restyle is open, which shows the theme as it is. A window
/// asks [`shown`] for the theme it draws with, so the overlay is applied
/// where the theme is read, not to the theme `layout.json` keeps.
#[cfg(feature = "plugins")]
pub mod overlay {
    use std::cell::{Cell, RefCell};

    use super::{Colour, Theme, token_index};

    thread_local! {
        /// Each colour a plugin sets, by its name as `layout.json` has it.
        static COLOURS: RefCell<Vec<(&'static str, u32)>> = const { RefCell::new(Vec::new()) };
        static PROTECTED: Cell<bool> = const { Cell::new(false) };
    }

    /// Sets the colours plugins lay over every theme.
    pub fn set(colours: Vec<(&'static str, u32)>) {
        COLOURS.set(colours);
    }

    /// Whether a dialog no plugin may restyle is open; it was before when
    /// this returns false for a change.
    pub fn protect(on: bool) -> bool {
        PROTECTED.replace(on) != on
    }

    /// `theme` with the plugins' colours over it, leaving out any that
    /// would make text hard to read on it.
    pub fn over(theme: &Theme) -> Theme {
        if PROTECTED.get() {
            return *theme;
        }
        COLOURS.with_borrow(|colours| {
            if colours.is_empty() {
                return *theme;
            }
            let named = |name: &str| {
                token_index(name)
                    .and_then(|index| theme.colour(index))
                    .map(Colour::argb)
            };
            let refused = crate::plugins::ui::unreadable(named, colours);
            for (token, why) in &refused {
                tracing::info!(token, why, "a plugin's colour was left out");
            }
            let mut shown = *theme;
            for (token, colour) in colours {
                if refused.iter().any(|(gone, _)| gone == token) {
                    continue;
                }
                if let Some(slot) = token_index(token).and_then(|index| shown.colour_mut(index)) {
                    *slot = Colour::from_argb(*colour);
                }
            }
            shown
        })
    }
}

/// Sets the colours plugins lay over every theme, shown the next time a
/// window draws.
#[cfg(feature = "plugins")]
pub fn set_overlay(colours: Vec<(&'static str, u32)>) {
    overlay::set(colours);
}

/// Shows the chosen theme without plugins' colours while a dialog no plugin
/// may restyle is open, such as the question before leaving for a link, and
/// with them again once it closes.
#[cfg(feature = "plugins")]
pub fn protect(open: bool) {
    overlay::protect(open);
}

/// The theme a window draws with: `theme`, with the plugins' colours over it
/// unless a dialog no plugin may restyle is open.
pub fn shown(theme: &Theme) -> Theme {
    #[cfg(feature = "plugins")]
    {
        overlay::over(theme)
    }
    #[cfg(not(feature = "plugins"))]
    {
        *theme
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_text_and_plain_button_labels_are_readable() {
        use crate::themes::check::contrast;

        for built_in in BUILT_IN {
            let theme = built_in.theme;
            let check = |ink: Colour, ground: Colour| {
                let ratio = contrast(ink.argb(), ground.argb());
                assert!(
                    ratio >= 4.5,
                    "{}: {} on {} has contrast {ratio:.2}:1",
                    built_in.name,
                    hex(ink),
                    hex(ground),
                );
            };
            for ink in [theme.text, theme.secondary, theme.muted, theme.link] {
                for ground in [theme.sidebar, theme.panel, theme.chat, theme.field] {
                    check(ink, ground);
                }
            }
            for ground in [theme.button_default, theme.button_default_hover] {
                check(theme.text, ground);
            }
        }
    }

    #[test]
    fn light_settings_panels_keep_controls_visible() {
        use crate::themes::check::contrast;

        for built_in in BUILT_IN.iter().filter(|built_in| !built_in.theme.dark) {
            let theme = built_in.theme;
            let ratio = |a: Colour, b: Colour| contrast(a.argb(), b.argb());
            for colour in [theme.line, theme.outline, theme.button_default] {
                assert!(
                    ratio(colour, theme.panel) >= 1.12,
                    "{}: {colour:?} blends into the settings panel",
                    built_in.name,
                );
            }
            assert!(
                ratio(theme.button_default_hover, theme.panel)
                    > ratio(theme.button_default, theme.panel)
            );
            for fill in [theme.button_default, theme.button_default_hover] {
                assert!(
                    ratio(theme.text, fill) >= 4.5,
                    "{}: the button label blends into {fill:?}",
                    built_in.name,
                );
            }
        }
    }

    #[test]
    fn colours_read_and_write_as_hex() {
        assert_eq!(parse("#ffbf47"), Some(Colour::rgb(0xffbf47)));
        assert_eq!(parse("#fff"), Some(Colour::rgb(0xffffff)));
        assert_eq!(parse("#ffbf4726").map(Colour::alpha), Some(0x26));
        assert_eq!(parse("ffbf47"), None);
        assert_eq!(hex(Colour::rgba(0xffffff10)), "#ffffff10");
        assert_eq!(hex(YAP.accent), "#ffbf47");
    }

    #[test]
    fn a_custom_theme_takes_its_bases_colour_for_any_it_lacks() {
        let stored = r##"{"id": "custom:1", "name": "Plum", "base": "nord",
            "colours": {"chat": "#2a1a3a", "nonsense": "#000", "rail": "blue"}}"##;
        let custom: Custom = serde_json::from_str(stored).unwrap();
        let nord = find("nord").unwrap().theme;
        assert_eq!(custom.base, "nord");
        assert_eq!(custom.theme.chat, Colour::rgb(0x2a1a3a));
        assert_eq!(custom.theme.rail, nord.rail, "not a colour");
        assert_eq!(custom.theme.dark, nord.dark);
        assert_eq!(
            chosen(Some("custom:1"), std::slice::from_ref(&custom)).1,
            custom.theme
        );
        assert_eq!(chosen(Some("gone"), &[custom]).0, "yap");
    }

    #[test]
    fn a_custom_theme_saved_before_its_own_parts_keeps_its_look() {
        // Plum changed its chat and text, and has no pill or header: they
        // show its own text and chat, not Nord's.
        let stored = r##"{"id": "custom:1", "name": "Plum", "base": "nord",
            "colours": {"chat": "#2a1a3a", "text": "#f0e0ff"}}"##;
        let custom: Custom = serde_json::from_str(stored).unwrap();
        assert_eq!(custom.parts, Parts::default());
        assert_eq!(
            custom.parts.shown(0, &custom.theme),
            Some(Colour::rgb(0xf0e0ff))
        );
        assert_eq!(
            custom.parts.shown(1, &custom.theme),
            Some(Colour::rgb(0x2a1a3a))
        );
        let written = serde_json::to_value(&custom).unwrap();
        assert!(written["colours"].get("pill").is_none(), "still follows");
        assert!(written["colours"].get("header").is_none(), "still follows");
    }

    #[test]
    fn a_custom_themes_own_parts_are_kept_by_a_packages_names() {
        let stored = r##"{"id": "custom:2", "name": "Frame", "base": "nord",
            "colours": {"chat": "#000000", "header": "#0a141d", "pill": "#d5a85a"}}"##;
        let custom: Custom = serde_json::from_str(stored).unwrap();
        assert_eq!(custom.parts.header, Some(Colour::rgb(0x0a141d)));
        assert_eq!(custom.parts.pill, Some(Colour::rgb(0xd5a85a)));
        assert_eq!(
            chosen(Some("custom:2"), std::slice::from_ref(&custom)).2,
            custom.parts
        );
        let written = serde_json::to_value(&custom).unwrap();
        assert_eq!(written["colours"]["header"], "#0a141d");
        assert_eq!(written["colours"]["pill"], "#d5a85a");
        let again: Custom = serde_json::from_value(written).unwrap();
        assert_eq!(again, custom);
    }

    #[test]
    fn a_part_follows_its_colour_until_its_set() {
        let mut theme = find("nord").unwrap().theme;
        let mut parts = Parts::default();
        theme.text = Colour::rgb(0x112233);
        theme.chat = Colour::rgb(0x445566);
        assert_eq!(parts.shown(0, &theme), Some(theme.text));
        assert_eq!(parts.shown(1, &theme), Some(theme.chat));
        parts.header = Some(Colour::rgb(0x0a141d));
        theme.chat = Colour::rgb(0x778899);
        theme.text = Colour::rgb(0xaabbcc);
        assert_eq!(
            parts.shown(0, &theme),
            Some(theme.text),
            "the pill still follows"
        );
        assert_eq!(parts.shown(1, &theme), Some(Colour::rgb(0x0a141d)));
        assert_eq!(parts.shown(2, &theme), None);
    }

    #[test]
    fn parts_follow_what_a_package_has_them_follow() {
        use crate::themes::package::{self, art::ArtSurface};
        for token in Parts::TOKENS {
            assert_eq!(token_index(token), None, "{token} isn't a palette colour");
        }
        // A package's `pill` follows its text, and a bare header shows the
        // chat's ground.
        assert!(package::EXTRA_COLOURS.contains(&Parts::TOKENS[0]));
        assert_eq!(package::follows(Parts::TOKENS[0]), Some(Parts::FOLLOWS[0]));
        assert_eq!(
            package::Surface::named(Parts::TOKENS[1]),
            Some(package::Surface::Header)
        );
        assert_eq!(ArtSurface::Header.ground(), Parts::FOLLOWS[1]);
        // No built-in theme has parts of its own.
        assert!(starts(&[]).all(|start| start.parts == Parts::default()));
    }

    #[test]
    fn a_custom_theme_round_trip_preserves_creator_and_folder() {
        let stored = r##"{"id":"custom:7","name":"Made","base":"yap",
            "creator":{"accent":16728000,"ground":1974048,"messages":"cards","corners":20},
            "folder":"themes/creator/custom-7","colours":{"chat":"#202124"}}"##;
        let custom: Custom = serde_json::from_str(stored).expect("owner custom theme");
        assert_eq!(
            custom.creator.as_ref().map(|creator| creator.messages),
            Some(crate::themes::creator::Messages::Cards)
        );
        assert_eq!(custom.folder.as_deref(), Some("themes/creator/custom-7"));
        let written = serde_json::to_value(&custom).expect("written again");
        assert_eq!(written["creator"]["messages"], "cards");
        assert_eq!(written["creator"]["corners"], 20);
        assert_eq!(written["folder"], "themes/creator/custom-7");
    }

    #[test]
    fn tokens_are_the_names_with_dashes() {
        assert_eq!(Theme::TOKENS.len(), Theme::NAMES.len());
        for (token, name) in Theme::TOKENS.iter().zip(Theme::NAMES) {
            assert_eq!(*token, super::token(name));
        }
        assert_eq!(YAP.by_token("row-hover"), Some(YAP.row_hover));
        assert_eq!(YAP.by_token("row_hover"), None);
    }

    #[test]
    fn a_theme_file_round_trips_every_colour_and_never_carries_an_id() {
        let mut midnight = find("nord").unwrap().theme;
        midnight.dark = false;
        midnight.chat = parse("#11223344").unwrap();
        let text = export("Midnight", "nord", &midnight, &Parts::default());
        assert!(text.contains("\"format\": \"yapfast-theme\""));
        assert!(!text.contains("\"id\""), "ids are the reader's to give");
        let imported = import(text.as_bytes()).unwrap();
        assert_eq!(imported.name, "Midnight");
        assert_eq!(imported.base, "nord");
        assert_eq!(imported.theme, midnight);
        assert_eq!(imported.skipped, 0);
        assert_eq!(imported.parts, Parts::default());

        // The parts it colours on its own travel in the file too.
        let parts = Parts {
            pill: parse("#d5a85a"),
            header: None,
        };
        let text = export("Midnight", "nord", &midnight, &parts);
        assert_eq!(import(text.as_bytes()).unwrap().parts, parts);

        // Every built-in theme survives it, so a custom theme made from any does.
        for built_in in &BUILT_IN {
            let text = export(
                built_in.name,
                built_in.id,
                &built_in.theme,
                &Parts::default(),
            );
            assert_eq!(
                import(text.as_bytes()).unwrap().theme,
                built_in.theme,
                "{}",
                built_in.id
            );
        }
    }

    #[test]
    fn a_theme_file_made_by_hand_or_another_version_still_loads() {
        // Colours it lacks take the base's; names and values it can't use are
        // dropped, and the unusable values counted.
        let file = br##"{
            "format": "yapfast-theme", "version": 1, "name": "Plum", "base": "dracula",
            "colours": { "chat": "#2a1a3a", "from-the-future": "#ffffff", "rail": "purple" }
        }"##;
        let imported = import(file).unwrap();
        let dracula = find("dracula").unwrap().theme;
        assert_eq!(imported.base, "dracula");
        assert_eq!(imported.skipped, 1);
        assert_eq!(
            imported.theme,
            Theme {
                chat: parse("#2a1a3a").unwrap(),
                ..dracula
            }
        );

        // An unknown or missing base is Yap, and a missing name gets one.
        let file = br##"{"format": "yapfast-theme", "version": 1, "base": "gone", "colours": {"chat": "#102030"}}"##;
        let imported = import(file).unwrap();
        assert_eq!(
            (imported.base, imported.name.as_str()),
            ("yap", "Imported theme")
        );

        // A name loses control characters and stops at a card's width.
        let long = "x".repeat(200);
        let file = format!(
            r##"{{"format": "yapfast-theme", "version": 1, "name": "A\u0000\nB{long}", "colours": {{"chat": "#102030"}}}}"##
        );
        let name = import(file.as_bytes()).unwrap().name;
        assert!(name.starts_with("AB"));
        assert_eq!(name.chars().count(), 48);
    }

    #[test]
    fn a_file_that_is_not_a_theme_is_turned_away_with_a_reason() {
        use ImportError::*;
        let refused = |text: &str| import(text.as_bytes()).unwrap_err();
        assert_eq!(refused("not json"), NotATheme);
        assert_eq!(refused("[]"), NotATheme);
        assert_eq!(
            refused(r##"{"name": "x", "colours": {"chat": "#102030"}}"##),
            NotATheme
        );
        assert_eq!(refused(r##"{"format": "other", "version": 1}"##), NotATheme);
        // A custom theme as layout.json keeps it is not a file to share.
        assert_eq!(
            refused(
                r##"{"id": "custom:1", "name": "x", "base": "yap", "colours": {"chat": "#102030"}}"##
            ),
            NotATheme
        );
        assert_eq!(
            refused(
                r##"{"format": "yapfast-theme", "version": 2, "colours": {"chat": "#102030"}}"##
            ),
            Newer
        );
        assert_eq!(
            refused(
                r##"{"format": "yapfast-theme", "version": 1, "colours": {"nope": "#102030"}}"##
            ),
            Empty
        );
        assert_eq!(
            refused(r##"{"format": "yapfast-theme", "version": 1}"##),
            Empty
        );
        let big = vec![b' '; FILE_LIMIT as usize + 1];
        assert_eq!(import(&big).unwrap_err(), TooLarge);
    }

    #[test]
    fn a_theme_file_is_named_after_the_theme_without_what_file_names_forbid() {
        assert_eq!(file_name("Plum"), "Plum.yapfast-theme.json");
        assert_eq!(file_name("a/b\\c:d*?"), "a-b-c-d.yapfast-theme.json");
        assert_eq!(file_name("../.."), "theme.yapfast-theme.json");
        assert_eq!(file_name("Rosé Pine"), "Rosé Pine.yapfast-theme.json");
    }
}
