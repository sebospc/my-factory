use std::collections::HashMap;

use crate::dispatch::{DispatchRule, Offer, OfferReason, Seat, Ticket};

const MIN: i64 = 60_000;
const NOW: i64 = 1_000 * MIN;
const RULE: DispatchRule = DispatchRule {
    idle_after_ms: 10 * MIN,
    reoffer_after_ms: 60 * MIN,
};

fn ticket(id: &str, assignee: &str, priority: u8) -> Ticket {
    Ticket {
        id: id.into(),
        assignee: assignee.into(),
        priority,
    }
}

fn idle_seat(name: &str, idle_minutes: i64) -> Seat {
    Seat {
        name: name.into(),
        idle_since_ms: Some(NOW - idle_minutes * MIN),
        has_work: false,
        queued: Vec::new(),
    }
}

fn offered(seats: &[Seat], ready: &[Ticket]) -> Vec<(String, String)> {
    RULE.offers(seats, ready, &HashMap::new(), NOW)
        .into_iter()
        .map(|offer| (offer.seat, offer.ticket))
        .collect()
}

fn pair(seat: &str, ticket: &str) -> (String, String) {
    (seat.into(), ticket.into())
}

#[test]
fn an_idle_seat_gets_its_most_urgent_ticket_then_the_lowest_id() {
    let ready = [
        ticket("mb-9", "ios", 1),
        ticket("mb-3", "ios", 2),
        ticket("mb-7", "ios", 1),
    ];
    let offers = RULE.offers(&[idle_seat("ios", 10)], &ready, &HashMap::new(), NOW);
    assert_eq!(
        (offers[0].ticket.as_str(), offers[0].idle_ms),
        ("mb-7", 10 * MIN),
        "the idle time goes into the event's reason"
    );
}

#[test]
fn only_tickets_assigned_to_the_seat_are_offered() {
    let ready = [ticket("mb-1", "android", 0), ticket("mb-2", "", 0)];
    assert_eq!(offered(&[idle_seat("ios", 30)], &ready), Vec::new());
}

#[test]
fn a_seat_busy_working_or_not_idle_long_enough_gets_nothing() {
    let ready = [
        ticket("mb-1", "ios", 0),
        ticket("mb-2", "android", 0),
        ticket("mb-3", "web", 0),
    ];
    let mut working = idle_seat("android", 60);
    working.has_work = true;
    let mut on_a_turn = idle_seat("web", 60);
    on_a_turn.idle_since_ms = None;
    assert_eq!(
        offered(&[idle_seat("ios", 9), working, on_a_turn], &ready),
        Vec::new()
    );
}

#[test]
fn the_head_of_its_queue_wins_over_priority_while_it_is_ready() {
    let ready = [ticket("mb-1", "ios", 0), ticket("mb-5", "ios", 3)];
    let mut seat = idle_seat("ios", 15);
    seat.queued = vec!["mb-5".into(), "mb-1".into()];
    let offers = RULE.offers(&[seat.clone()], &ready, &HashMap::new(), NOW);
    assert_eq!(offers[0].ticket, "mb-5");
    assert_eq!(offers[0].reason, OfferReason::Queued);

    seat.queued = vec!["mb-8".into(), "mb-5".into()];
    let offers = RULE.offers(&[seat], &ready, &HashMap::new(), NOW);
    assert_eq!(
        (offers[0].ticket.as_str(), offers[0].reason),
        ("mb-1", OfferReason::TopReady),
        "a queue head that is not ready falls back to priority, not to the next queued"
    );
}

#[test]
fn the_same_offer_waits_out_the_reoffer_window() {
    let ready = [ticket("mb-1", "ios", 0)];
    let seats = [idle_seat("ios", 120)];
    let just_inside = HashMap::from([(pair("ios", "mb-1"), NOW - 59 * MIN)]);
    assert_eq!(RULE.offers(&seats, &ready, &just_inside, NOW), Vec::new());
    let at_the_line = HashMap::from([(pair("ios", "mb-1"), NOW - 60 * MIN)]);
    assert_eq!(RULE.offers(&seats, &ready, &at_the_line, NOW).len(), 1);
}

#[test]
fn every_idle_seat_is_offered_in_the_same_tick() {
    let ready = [ticket("mb-1", "ios", 1), ticket("mb-2", "android", 1)];
    assert_eq!(
        offered(&[idle_seat("ios", 10), idle_seat("android", 40)], &ready),
        [pair("ios", "mb-1"), pair("android", "mb-2")]
    );
}

#[test]
fn an_offer_becomes_an_event_that_says_why() {
    let offer = Offer {
        seat: "ios".into(),
        ticket: "mb-7".into(),
        reason: OfferReason::TopReady,
        idle_ms: 12 * MIN + 59_000,
    };
    let event = offer.event(NOW, "foreman").unwrap();
    assert_eq!(event.kind, "dispatch.offered");
    assert_eq!(event.subject, "ios");
    assert_eq!(event.data, "ticket=mb-7");
    assert_eq!(
        event.reason,
        "idle 12 min with nothing in work; its top ready ticket"
    );
}
