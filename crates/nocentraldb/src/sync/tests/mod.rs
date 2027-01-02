//! The SDK syncing with the relay server on SQLite, run locally (RFC 0007,
//! "The protocol" and "Island mode"; RFC 0009, "Sync and status").
//!
//! These tests sit inside the crate because they open a database as a
//! simulated member with a known member key and account key: the relay
//! must let that account create spaces, and another simulated member must
//! add it to a space. The SDK keeps its keys to itself (RFC 0009); only
//! `reopen` writes them into a key file of the SDK's format first.

#[path = "../../../../ncdb-relay-server/tests/support/mod.rs"]
pub(crate) mod relay_support;

mod account_devices;
mod account_space;
mod account_spaces;
mod added;
mod admission;
mod auth;
mod backoff;
pub(crate) mod beside;
mod beside_follow;
mod beside_hold;
mod beside_person_keys;
mod beside_write;
mod causal;
mod close;
mod codes;
mod compacted;
mod compacting;
mod confirmed;
mod connect_after;
mod counts;
mod edge_moves;
mod edges;
mod erase;
mod erase_agents;
mod erasures;
pub(crate) mod fake;
mod follow;
pub(crate) mod gate;
mod inline_files;
mod join;
mod keys_relay;
mod large;
mod late_removal;
mod list;
mod live;
mod lost_answer;
mod lost_device;
mod members;
mod merge;
mod middleman;
mod move_back;
mod move_objects;
mod moves;
mod network_back;
mod newest_model;
mod origin;
mod pair_again;
mod pairing;
mod pairing_agent;
mod pairing_agent_spaces;
mod pairing_challenge;
mod pairing_challenge_kept;
mod pairing_challenge_order;
mod pairing_error_fields;
mod pairing_mailbox;
mod pairing_mailbox_lapse;
mod pairing_mailbox_order;
mod pairing_one_scan;
mod pairing_replaced;
mod pairing_requests_list;
mod pairing_syncing;
mod parked_known;
mod pause;
mod stored_file_aged_urls;
mod stored_file_all;
mod stored_file_cache_limit;
mod stored_file_loads;
mod stored_file_move_back;
mod stored_file_move_copy;
mod stored_file_move_refusals;
mod stored_file_moves;
mod stored_file_part_ends;
mod stored_file_push_order;
mod stored_file_smoke;
mod stored_file_waves;
mod stored_files;
// The editor binding (NOC-461), built only with the compiler cfg
// `ncdb_rich_text`.
mod person_keys;
mod person_keys_cursor;
mod person_keys_put_cut;
mod person_keys_reopen;
mod person_keys_scale;
mod person_keys_too_large;
mod personal;
mod provisional;
mod pull;
mod push;
mod push_again;
mod push_pages;
mod readd_after_erasure;
mod reconnect;
mod recover_waiting;
mod refusals;
mod refused_kept;
mod relay_bound;
mod relay_lost;
mod relay_lost_person_keys;
mod relay_token;
mod relay_url;
mod remove_after_erasure;
mod remove_member;
mod remove_member_newer_key;
mod removed;
mod removed_joining;
mod renewed_key;
mod reopen;
#[cfg(ncdb_rich_text)]
mod rich_text_move_lost;
#[cfg(ncdb_rich_text)]
mod rich_text_roles;
mod rotation;
mod session_ends;
mod slow_relay;
mod space_status;
mod space_status_sync;
mod spaces;
mod spaces_subscribe;
mod stall;
mod sub_agent;
pub(crate) mod support;
mod take_back;
mod timeouts;
mod two_devices;
mod upgraded_relay;
mod upload_refused;
mod wss;
