//! Predetermined hands with independently known winners.
//!
//! Each test deals a scripted deck through a full match and checks who won and
//! exactly how many chips moved. The expected result is never computed by the
//! engine's code: it is worked out by hand in the comment above each test,
//! from the standard ranking of poker hands and the standard rules for split
//! pots, odd chips and side pots. If the evaluator, the pot builder or the
//! payout logic disagrees with that hand calculation, a test fails.
//!
//! The bots never fold and never raise unless a test says so, so every hand
//! reaches a showdown with a pot that is easy to count: heads-up at 50/100 the
//! small blind calls, the big blind checks, and the pot is 200.

use holdem_agent::{Action, Agent, Card, MatchContext, PlayerView, SeatId};
use holdem_engine::{MatchConfig, MatchEvent, Native, Seated, Table};
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------ bots

/// Checks when it can and calls when it cannot.
struct Caller;

impl Agent for Caller {
    fn name(&self) -> &str {
        "caller"
    }
    fn entry(&mut self, _: &MatchContext) {}
    fn on_action(&mut self, v: &PlayerView<'_>) -> Action {
        if v.to_call == 0 {
            Action::Check
        } else {
            Action::Call
        }
    }
}

fn seat<A: Agent + 'static>(a: A) -> Box<dyn Seated> {
    Box::new(Native(a))
}

// ------------------------------------------------------------------ decks

fn card(s: &str) -> Card {
    Card::parse(s).unwrap_or_else(|| panic!("not a card: {s:?}"))
}

fn cards(s: &str) -> Vec<Card> {
    s.split_whitespace().map(card).collect()
}

/// A deck in the order the engine deals it: each seat's two hole cards in
/// seat order, then burn, three flop cards, burn, turn, burn, river.
///
/// `holes` is one string per seat, `board` the five board cards. The burns
/// are cards nobody holds and nobody sees, so they are taken from what is
/// left of the deck.
fn deck(holes: &[&str], board: &str) -> Vec<Card> {
    let mut dealt: Vec<Card> = holes.iter().flat_map(|h| cards(h)).collect();
    let board = cards(board);
    assert_eq!(board.len(), 5, "a board is five cards");
    let used: Vec<Card> = dealt.iter().chain(&board).copied().collect();
    let mut burns = (0..52u8).map(Card).filter(|c| !used.contains(c));
    let mut burn = || burns.next().expect("a spare card to burn");

    dealt.push(burn());
    dealt.extend(&board[0..3]);
    dealt.push(burn());
    dealt.push(board[3]);
    dealt.push(burn());
    dealt.push(board[4]);
    dealt
}

// ------------------------------------------------------------------ running

/// What a test needs to know about a match: the final stacks, and every pot
/// with its winners and the class of the winning hand.
#[derive(Default)]
struct Outcome {
    stacks: Vec<u64>,
    pots: Vec<(u64, Vec<SeatId>, Option<String>)>,
    holes: Vec<Vec<Option<[Card; 2]>>>,
    boards: Vec<Vec<Card>>,
}

fn play(agents: Vec<Box<dyn Seated>>, decks: Vec<Vec<Card>>) -> Outcome {
    let n = agents.len() as u64;
    let hands = decks.len() as u32;
    let cfg = MatchConfig {
        starting_stack: 10_000,
        small_blind: 50,
        big_blind: 100,
        max_hands: Some(hands),
        scripted_decks: decks,
        ..MatchConfig::default()
    };

    let log = Arc::new(Mutex::new(Outcome::default()));
    let sink = log.clone();
    let observer = move |ev: &MatchEvent| {
        let mut o = sink.lock().unwrap();
        match ev {
            MatchEvent::HandStart { holes, .. } => {
                o.holes.push(holes.clone());
                o.boards.push(Vec::new());
            }
            MatchEvent::BoardDealt { board, .. } => *o.boards.last_mut().unwrap() = board.clone(),
            MatchEvent::PotAwarded {
                amount,
                winners,
                hand_class,
                ..
            } => o.pots.push((*amount, winners.clone(), hand_class.clone())),
            _ => {}
        }
    };

    let mut t = Table::new(cfg, agents).with_observer(Box::new(observer));
    t.run();
    assert_eq!(
        t.hands_played, hands,
        "every scripted hand should be played"
    );

    let mut o = std::mem::take(&mut *log.lock().unwrap());
    o.stacks = (0..t.n()).map(|i| t.stack(i)).collect();
    assert_eq!(o.stacks.iter().sum::<u64>(), 10_000 * n, "chips conserved");
    o
}

/// One heads-up hand between two callers.
fn heads_up(hole0: &str, hole1: &str, board: &str) -> Outcome {
    play(
        vec![seat(Caller), seat(Caller)],
        vec![deck(&[hole0, hole1], board)],
    )
}

// ------------------------------------------------------------------ the deal

#[test]
fn a_scripted_deck_deals_exactly_the_cards_it_lists() {
    // If the deal order were wrong — hole cards alternating between seats, or
    // no burns — every other test here would be checking a different hand
    // from the one written in it. So check the deal itself first.
    let o = heads_up("As Kd", "7c 7h", "2s 3s 4s 5d 9h");

    let holes = &o.holes[0];
    assert_eq!(holes[0], Some([card("As"), card("Kd")]));
    assert_eq!(holes[1], Some([card("7c"), card("7h")]));
    assert_eq!(o.boards[0], cards("2s 3s 4s 5d 9h"));
}
