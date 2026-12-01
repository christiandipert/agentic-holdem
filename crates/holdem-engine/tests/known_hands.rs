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

/// Folds to any bet, checks when it is free.
struct Folder;

impl Agent for Folder {
    fn name(&self) -> &str {
        "folder"
    }
    fn entry(&mut self, _: &MatchContext) {}
    fn on_action(&mut self, v: &PlayerView<'_>) -> Action {
        if v.to_call == 0 {
            Action::Check
        } else {
            Action::Fold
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
    play_at(agents, decks, 50, 100)
}

/// `play`, at blinds other than 50/100.
fn play_at(agents: Vec<Box<dyn Seated>>, decks: Vec<Vec<Card>>, sb: u64, bb: u64) -> Outcome {
    let n = agents.len() as u64;
    let hands = decks.len() as u32;
    let cfg = MatchConfig {
        starting_stack: 10_000,
        small_blind: sb,
        big_blind: bb,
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

// ------------------------------------------------------------------ rankings
//
// Heads-up, both bots check it down: a 200 pot, so the winner ends on 10,100
// and the loser on 9,900. The winning seat alternates between tests, so an
// engine that favoured one seat could not pass them all.

/// The single pot went to `winner`, with a hand of class `class`.
fn assert_won(o: &Outcome, winner: usize, class: &str) {
    let loser = 1 - winner;
    assert_eq!(o.pots.len(), 1, "one pot, no side pots: {:?}", o.pots);
    assert_eq!(o.pots[0].0, 200);
    assert_eq!(
        o.pots[0].1,
        vec![winner as SeatId],
        "pot went to the wrong seat"
    );
    assert_eq!(o.pots[0].2.as_deref(), Some(class));
    assert_eq!(o.stacks[winner], 10_100);
    assert_eq!(o.stacks[loser], 9_900);
}

#[test]
fn the_kicker_decides_between_equal_pairs() {
    // Board Ah Kd 7c 4s 2h. Both hold an ace, so both have a pair of aces
    // with the board's king:
    //   seat 0  As Qc  ->  A A K Q 7
    //   seat 1  Ac Jd  ->  A A K J 7
    // The fourth card decides it: queen beats jack. Seat 0.
    let o = heads_up("As Qc", "Ac Jd", "Ah Kd 7c 4s 2h");
    assert_won(&o, 0, "pair");
}

#[test]
fn a_flush_beats_a_straight() {
    // Board 9h 8h 7c 2h Kd.
    //   seat 0  Ts 6d  ->  T 9 8 7 6, a straight
    //   seat 1  Ah 3h  ->  Ah 9h 8h 3h 2h, a flush (five hearts)
    // A flush outranks a straight. Seat 1.
    let o = heads_up("Ts 6d", "Ah 3h", "9h 8h 7c 2h Kd");
    assert_won(&o, 1, "flush");
}

#[test]
fn the_wheel_is_the_lowest_straight() {
    // Board 5c 4d 3h Ks 9d.
    //   seat 0  Ah 2s  ->  5 4 3 2 A, the "wheel": the ace plays low, so this
    //                      is a five-high straight
    //   seat 1  6c 7s  ->  7 6 5 4 3, a seven-high straight
    // Seven-high beats five-high. An evaluator that lets the ace play high
    // inside the wheel would give it to seat 0. Seat 1.
    let o = heads_up("Ah 2s", "6c 7s", "5c 4d 3h Ks 9d");
    assert_won(&o, 1, "straight");
}

#[test]
fn a_pair_in_the_hand_can_be_counterfeited_by_the_board() {
    // Board Kh Kd Qs Qc 8h: two pair is already on the board.
    //   seat 0  7s 7d  ->  K K Q Q 8. Only five cards play, so the sevens
    //                      are not part of the hand: they are counterfeited
    //   seat 1  Ah 2c  ->  K K Q Q A
    // Same two pair; the ace kicker beats the eight. Seat 1.
    let o = heads_up("7s 7d", "Ah 2c", "Kh Kd Qs Qc 8h");
    assert_won(&o, 1, "two_pair");
}

#[test]
fn a_full_house_is_ranked_by_its_three_of_a_kind_first() {
    // Board 9s 9d 4c 4h Kc.
    //   seat 0  9h 2c  ->  9 9 9 4 4, nines full of fours
    //   seat 1  4s 3d  ->  4 4 4 9 9, fours full of nines
    // Both are full houses of nines and fours. The rank of the three of a
    // kind decides first, so nines full beats fours full. Seat 0.
    let o = heads_up("9h 2c", "4s 3d", "9s 9d 4c 4h Kc");
    assert_won(&o, 0, "full_house");
}

#[test]
fn flushes_are_compared_card_by_card_from_the_top() {
    // Board Ah 9h 6h 3c 2d: three hearts, so both make a flush.
    //   seat 0  Qh Jh  ->  A Q J 9 6
    //   seat 1  Kh 4h  ->  A K 9 6 4
    // Compare from the top: ace and ace, then king beats queen, and nothing
    // after that matters. Seat 1 — even though seat 0's cards add up to more,
    // which is exactly the mistake this case would catch.
    let o = heads_up("Qh Jh", "Kh 4h", "Ah 9h 6h 3c 2d");
    assert_won(&o, 1, "flush");
}

// ------------------------------------------------------------------ split pots

#[test]
fn when_the_board_plays_the_pot_is_split() {
    // Board 9h Td Jc Qs Kh is a king-high straight by itself. Neither hand
    // can improve it: no ace for a higher straight, and only two hearts.
    //   seat 0  2c 3d  ->  K Q J T 9
    //   seat 1  4c 5d  ->  K Q J T 9
    // Identical hands, so the 200 pot is split 100 each and nobody gains.
    let o = heads_up("2c 3d", "4c 5d", "9h Td Jc Qs Kh");
    assert_eq!(o.pots.len(), 1);
    assert_eq!(o.pots[0].1, vec![0, 1], "both seats win the pot");
    assert_eq!(o.pots[0].2.as_deref(), Some("straight"));
    assert_eq!(o.stacks, vec![10_000, 10_000]);
}

#[test]
fn the_odd_chip_goes_to_the_first_winner_left_of_the_button() {
    // Three seats at 25/50. Seat 0 has the button, seat 1 the small blind,
    // seat 2 the big blind.
    //   preflop: seat 0 calls 50, seat 1 folds its 25, seat 2 checks
    //   pot: 50 + 25 + 50 = 125, checked down between seats 0 and 2
    // Board 9h Td Jc Qs Kh again plays for both, so they split 125: 62 each
    // and one chip over. By the standard rule the odd chip goes to the first
    // winner clockwise from the button: seat 1 is next but folded, so seat 2.
    //   seat 0  10,000 - 50 + 62  =  10,012
    //   seat 1  10,000 - 25       =   9,975
    //   seat 2  10,000 - 50 + 63  =  10,013
    let agents = vec![seat(Caller), seat(Folder), seat(Caller)];
    let d = deck(&["2c 3d", "7c 7d", "4c 5d"], "9h Td Jc Qs Kh");
    let o = play_at(agents, vec![d], 25, 50);

    assert_eq!(o.pots.len(), 1);
    assert_eq!(o.pots[0].0, 125);
    assert_eq!(o.pots[0].1, vec![0, 2], "the folded seat wins nothing");
    assert_eq!(o.stacks, vec![10_012, 9_975, 10_013]);
}

// ------------------------------------------------------------------ side pots

/// Checks and calls through hand 1, then goes all-in on every decision.
struct ShoveFromHand2;

impl Agent for ShoveFromHand2 {
    fn name(&self) -> &str {
        "shove_from_hand_2"
    }
    fn entry(&mut self, _: &MatchContext) {}
    fn on_action(&mut self, v: &PlayerView<'_>) -> Action {
        if v.hand_number >= 2 {
            Action::AllIn
        } else if v.to_call == 0 {
            Action::Check
        } else {
            Action::Call
        }
    }
}

#[test]
fn a_short_all_in_wins_only_the_main_pot() {
    // Every seat starts on 10,000, so hand 1 makes the stacks uneven.
    //
    // Hand 1, blinds 50/100, everyone checks or calls: a 300 pot.
    //   Board Ks Kd 7c 4h 2s
    //   seat 0  3c 5d  ->  K K 7 5 4
    //   seat 1  Ah 9c  ->  K K A 9 7
    //   seat 2  Ad 9h  ->  K K A 9 7
    // Each has one pair, the board's kings. Seats 1 and 2 tie on the A 9 7
    // kickers and split 300; seat 0's 7 5 4 loses its 100.
    //   stacks: 9,900 / 10,050 / 10,050
    //
    // Hand 2, everyone all-in. Seat 0 can only put in 9,900, so:
    //   main pot  3 x 9,900          = 29,700, any of the three can win it
    //   side pot  2 x (10,050-9,900) =    300, only seats 1 and 2 can
    //   Board 2c 7d 9s Jh 3c
    //   seat 0  As Ad  ->  pair of aces, the best hand: wins the main pot
    //   seat 1  Ks Kd  ->  pair of kings: best of the two in the side pot
    //   seat 2  Qs Qd  ->  pair of queens: wins nothing
    //   stacks: 29,700 / 300 / 0
    //
    // An engine that ignored eligibility would give seat 0 all 30,000.
    let agents = vec![
        seat(ShoveFromHand2),
        seat(ShoveFromHand2),
        seat(ShoveFromHand2),
    ];
    let hand1 = deck(&["3c 5d", "Ah 9c", "Ad 9h"], "Ks Kd 7c 4h 2s");
    let hand2 = deck(&["As Ad", "Ks Kd", "Qs Qd"], "2c 7d 9s Jh 3c");
    let o = play(agents, vec![hand1, hand2]);

    assert_eq!(
        o.pots[0],
        (300, vec![1, 2], Some("pair".into())),
        "hand 1 is a split"
    );
    assert_eq!(
        o.pots[1..],
        [
            (29_700, vec![0], Some("pair".into())),
            (300, vec![1], Some("pair".into())),
        ],
        "hand 2: main pot to seat 0, side pot to seat 1"
    );
    assert_eq!(o.stacks, vec![29_700, 300, 0]);
}
