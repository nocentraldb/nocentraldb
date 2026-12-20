//! The SDK's pairing messages (RFC 0019, "In the protocol") read as the
//! relay reads them, and the relay's read as the SDK reads them: both sides
//! write the same keys.

use ncdb_core::ids::MemberId;
use ncdb_relay::store::pairing::RequestId;
use ncdb_relay::wire::{self as relay, Closed, PairingRequest as Sent, Request};

use super::super::{Answer, decode, mapped_code};
use super::*;

fn read(bytes: Vec<u8>) -> Sent {
    match relay::decode(&bytes).unwrap() {
        Request::Pairing(request) => request,
        _ => panic!("a pairing request"),
    }
}

const ID: [u8; 16] = [0x16; 16];

#[test]
fn the_relay_reads_what_a_new_device_sends() {
    assert_eq!(
        read(mailbox(4, &[0x01; 32])),
        Sent::Mailbox {
            req: 4,
            identity: [0x01; 32]
        }
    );
    assert_eq!(
        read(request_pairing(5, &[0x01; 32], &[0x02; 317])),
        Sent::RequestPairing {
            req: 5,
            identity: [0x01; 32],
            sealed: vec![0x02; 317]
        }
    );
    assert_eq!(
        read(pairing_status(6, &ID)),
        Sent::PairingStatus {
            req: 6,
            id: RequestId(ID)
        }
    );
    assert_eq!(
        read(withdraw_pairing(7, &ID)),
        Sent::WithdrawPairing {
            req: 7,
            id: RequestId(ID)
        }
    );
}

#[test]
fn the_relay_reads_what_a_device_of_the_account_sends() {
    assert_eq!(
        read(follow_mailbox(8, &[0x03; 40], &[0x04; 50])),
        Sent::FollowMailbox {
            req: 8,
            certificate: vec![0x03; 40],
            record: vec![0x04; 50]
        }
    );
    assert_eq!(read(unfollow_mailbox(9)), Sent::UnfollowMailbox { req: 9 });
    assert_eq!(
        read(answer_pairing(10, &ID, Some(&[0x05; 398]))),
        Sent::AnswerPairing {
            req: 10,
            id: RequestId(ID),
            sealed: Some(vec![0x05; 398])
        }
    );
    assert_eq!(
        read(answer_pairing(11, &ID, None)),
        Sent::AnswerPairing {
            req: 11,
            id: RequestId(ID),
            sealed: None
        }
    );
}

#[test]
fn the_sdk_reads_what_the_relay_sends() {
    match decode(&relay::mailbox(3, &[0x01; 32], &[0x09; 20])).unwrap() {
        Answer::Mailbox { req, record } => {
            assert_eq!((req, record), (3, vec![0x09; 20]));
        }
        _ => panic!("mailbox"),
    }
    match decode(&relay::pairing_posted(4, RequestId(ID), 1_000, None)).unwrap() {
        Answer::PairingPosted {
            req,
            id,
            until,
            positions,
        } => assert_eq!((req, id, until, positions), (4, ID, 1_000, None)),
        _ => panic!("pairing-posted"),
    }
    let request = relay::pairing_request(RequestId(ID), MemberId([0x07; 32]), 10, 20, &[0x08; 317]);
    match decode(&request).unwrap() {
        Answer::PairingRequest {
            id,
            member,
            posted_at,
            until,
            sealed,
        } => {
            assert_eq!((id, member, posted_at, until), (ID, [0x07; 32], 10, 20));
            assert_eq!(sealed, vec![0x08; 317]);
        }
        _ => panic!("pairing-request"),
    }
    match decode(&relay::pairing_answer(
        None,
        RequestId(ID),
        Some(&[0x05; 398]),
    ))
    .unwrap()
    {
        Answer::PairingReply { req, id, sealed } => {
            assert_eq!((req, id, sealed), (None, ID, Some(vec![0x05; 398])));
        }
        _ => panic!("pairing-answer"),
    }
    match decode(&relay::pairing_answer(Some(6), RequestId(ID), None)).unwrap() {
        Answer::PairingReply { req, id, sealed } => {
            assert_eq!((req, id, sealed), (Some(6), ID, None));
        }
        _ => panic!("pairing-answer"),
    }
    match decode(&relay::pairing_closed(RequestId(ID), Closed::Lapsed)).unwrap() {
        Answer::PairingClosed { id, reason } => assert_eq!((id, reason.as_str()), (ID, "lapsed")),
        _ => panic!("pairing-closed"),
    }
}

#[test]
fn the_two_new_codes_reach_the_sdk_as_they_are() {
    assert_eq!(mapped_code("unknown_mailbox"), "unknown_mailbox");
    assert_eq!(mapped_code("unknown_request"), "unknown_request");
}

#[test]
fn the_relay_reads_what_the_one_scan_way_sends() {
    assert_eq!(
        read(wait_pairing(11, &[0x01; 32])),
        Sent::WaitPairing {
            req: 11,
            identity: [0x01; 32]
        }
    );
    assert_eq!(
        read(send_pairing(12, &[0x05; 32], &[0x06; 398])),
        Sent::SendPairing {
            req: 12,
            member: MemberId([0x05; 32]),
            sealed: vec![0x06; 398]
        }
    );
}

#[test]
fn the_relay_reads_the_challenge_a_device_of_the_account_sends() {
    assert_eq!(
        read(challenge_pairing(13, &ID, [3, 17])),
        Sent::ChallengePairing {
            req: 13,
            id: RequestId(ID),
            positions: [3, 17]
        }
    );
}

#[test]
fn the_sdk_reads_the_positions_the_relay_sends() {
    match decode(&relay::pairing_challenge(RequestId(ID), [3, 17])).unwrap() {
        Answer::PairingChallenge { id, positions } => assert_eq!((id, positions), (ID, [3, 17])),
        _ => panic!("pairing-challenge"),
    }
    match decode(&relay::pairing_posted(
        4,
        RequestId(ID),
        1_000,
        Some([1, 32]),
    ))
    .unwrap()
    {
        Answer::PairingPosted { positions, .. } => assert_eq!(positions, Some([1, 32])),
        _ => panic!("pairing-posted"),
    }
    match decode(&relay::pairing_closed(RequestId(ID), Closed::Challenged)).unwrap() {
        Answer::PairingClosed { id, reason } => {
            assert_eq!((id, reason.as_str()), (ID, "challenged"));
        }
        _ => panic!("pairing-closed"),
    }
}

#[test]
fn positions_of_another_shape_are_unreadable() {
    use ncdb_core::cbor::{self, Key, Value};
    let challenge = |positions: Value| {
        let map = std::collections::BTreeMap::from([
            (Key::Unsigned(1), Value::Text("pairing-challenge".into())),
            (Key::Unsigned(3), Value::Bytes(ID.to_vec())),
            (Key::Unsigned(4), positions),
        ]);
        decode(&cbor::encode(&Value::Map(map)))
    };
    let list = |items: &[u64]| Value::Array(items.iter().map(|p| Value::Unsigned(*p)).collect());
    for bad in [
        list(&[3]),
        list(&[17, 3]),
        list(&[3, 3]),
        list(&[0, 3]),
        list(&[3, 33]),
        list(&[3, 17, 20]),
        Value::Bytes(vec![3, 17]),
    ] {
        assert!(challenge(bad).is_err());
    }
    assert!(challenge(list(&[3, 17])).is_ok());
}
