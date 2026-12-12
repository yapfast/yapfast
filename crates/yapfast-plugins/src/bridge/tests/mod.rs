#[allow(unused_imports, reason = "shared imports for the submodules")]
use super::*;

use crate::grants::Grants;
#[allow(unused_imports, reason = "shared imports for the submodules")]
use crate::network::{ConnectPlan, NetworkGate, Resolver, Served, Transport};
// used by the parts, not this file
#[allow(unused_imports, reason = "shared imports for the submodules")]
use futures_util::future::BoxFuture;
// used by the parts, not this file
#[allow(unused_imports, reason = "shared imports for the submodules")]
use futures_util::stream::{self, StreamExt};
// used by the parts, not this file
#[allow(unused_imports, reason = "shared imports for the submodules")]
use std::net::IpAddr;
#[allow(unused_imports, reason = "shared imports for the submodules")]
use yapfast_plugin_api::PluginManifest;
use yapfast_plugin_api::event::Network;

mod support_01;
mod support_02;
mod support_03;
mod support_world;
#[allow(unused_imports, reason = "shared imports for the submodules")]
use support_01::*;
#[allow(unused_imports, reason = "shared imports for the submodules")]
use support_02::*;
#[allow(unused_imports, reason = "shared imports for the submodules")]
use support_03::*;
#[allow(unused_imports, reason = "shared imports for the submodules")]
use support_world::*;

mod part_01;
mod part_02;
mod part_03;
mod part_04;
mod part_05;
mod part_06;
mod part_07;
mod part_08;
mod part_09;
mod part_10;
mod part_11;
mod part_12;
mod part_13;
mod part_14;
mod part_15;
mod part_16;
mod part_17;
mod part_18;
mod part_19;
mod part_hardening;
mod part_ids;
mod part_keys;
mod part_next;
mod part_panes;
mod part_perm_holes;
mod part_privacy;
mod part_r14b;
mod part_r18;
mod part_r19;
mod part_r20;
mod part_r21;
mod part_sounds;
