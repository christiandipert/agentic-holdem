// go_pushfold - a stack-depth specialist for the Agentic Poker Arena.
//
// Strategy, in one line: when the stacks are shallow, move all-in or fold and
// nothing in between; when they are deep, play small and wait.
//
// Why depth and nothing else
// --------------------------
// Every other house bot asks "how good is my hand?". This one asks "how deep
// are we?" first, and that single number changes its whole game. Push/fold is
// the one part of hold'em that is genuinely solved: below about twelve big
// blinds, a heads-up player's optimal strategy really is a two-column chart of
// hands to shove and hands to fold, because there is no meaningful postflop
// play left to have. Above that depth the chart stops applying, and the bot
// switches to playing small pots and folding to pressure.
//
// This makes it the bot most sensitive to the arena's own settings. Start a
// match at `--chips 1000` with 50/100 blinds and it is in push/fold mode from
// hand 1 and dangerous; start at 20,000 and it spends the whole match in its
// cautious mode and bleeds. That is a feature: it is the house bot that shows
// how much the starting stack changes what "good play" even means.
//
// How it decides
// --------------
//   Effective stack - the shortest live stack at the table, counting chips
//   already committed, measured in big blinds. Shoving someone off 200 chips
//   when you both have 20,000 behind is not a shove, so the number that
//   matters is the one that can actually be put all-in.
//
//   Shallow (under ~13 bb) - a push/fold chart, written as rules rather than a
//   169-cell table: shorter stack, wider shoves. Facing a bet it either calls
//   all-in with a hand in the calling range or folds; it never makes a small
//   raise, because a small raise out of a 10 bb stack commits you anyway and
//   gives the opponent a cheap look.
//
//   Deep (over ~13 bb) - small pots. Raise a narrow premium range, call cheap
//   bets with anything playable, fold to real pressure, and never bluff.
//
// Assumptions where the brief is open
// -----------------------------------
//   * The depth threshold is 13 bb, and the chart widths below it are the
//     standard shape of a heads-up push/fold solution rather than a solved
//     table - close enough that the difference is not what decides a match
//     here, and simple enough to read off the source.
//   * Antes are ignored when computing depth. The arena defaults to none, and
//     an ante shortens the effective stack in a way that would want the whole
//     chart re-derived rather than nudged.
//
// Build: make      (or: go build -o pushfold bot.go)

package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"strings"
)

const protocolVersion = 1

const ranks = "23456789TJQKA"

// Go has a JSON parser in the standard library, so unlike the C++ and Java
// bots there is nothing to hand-write here. Fields the engine adds later are
// ignored automatically, which is exactly what the forward-compatibility rule
// in AGENT_SPEC.md 6.2 asks for.
type seat struct {
	Seat      int    `json:"seat"`
	Stack     int64  `json:"stack"`
	StreetBet int64  `json:"street_bet"`
	Committed int64  `json:"committed"`
	Status    string `json:"status"`
}

type logEntry struct {
	Seat   int    `json:"seat"`
	Street string `json:"street"`
	Action string `json:"action"`
	Amount int64  `json:"amount"`
}

type message struct {
	Type   string `json:"type"`
	ID     uint64 `json:"id"`
	Me     int    `json:"me"`
	Seats  []seat `json:"seats"`
	Street string `json:"street"`
	Button int    `json:"button"`

	Hole  []string `json:"hole"`
	Board []string `json:"board"`

	Pot        int64 `json:"pot"`
	CurrentBet int64 `json:"current_bet"`
	ToCall     int64 `json:"to_call"`
	MinRaiseTo int64 `json:"min_raise_to"`
	MaxRaiseTo int64 `json:"max_raise_to"`
	BigBlind   int64 `json:"big_blind"`

	HandLog []logEntry `json:"hand_log"`

	// entry only
	NSeats        int   `json:"n_seats"`
	StartingStack int64 `json:"starting_stack"`
}

type reply struct {
	V      int    `json:"v"`
	Type   string `json:"type"`
	ID     uint64 `json:"id"`
	Action string `json:"action,omitempty"`
	Amount *int64 `json:"amount,omitempty"`
	Name   string `json:"name,omitempty"`
	Author string `json:"author,omitempty"`
	Lang   string `json:"language,omitempty"`
}

var out = bufio.NewWriter(os.Stdout)

// One JSON object per line, flushed. A buffered line looks exactly like a bot
// that never answered.
func send(r reply) {
	r.V = protocolVersion
	enc, err := json.Marshal(r)
	if err != nil {
		logf("cannot encode reply: %v", err)
		return
	}
	out.Write(enc)
	out.WriteByte('\n')
	out.Flush()
}

func logf(format string, args ...interface{}) {
	fmt.Fprintf(os.Stderr, "go_pushfold: "+format+"\n", args...)
}

func rankOf(card string) int {
	if len(card) < 2 {
		return -1
	}
	return strings.IndexByte(ranks, card[0])
}

// --------------------------------------------------------------- the chart

// hand describes a starting hand the way a push/fold chart does.
type hand struct {
	hi, lo int  // rank indices, hi >= lo
	suited bool
	pair   bool
}

func classify(hole []string) hand {
	a, b := rankOf(hole[0]), rankOf(hole[1])
	if b > a {
		a, b = b, a
	}
	return hand{
		hi:     a,
		lo:     b,
		suited: hole[0][1] == hole[1][1],
		pair:   a == b,
	}
}

// shove reports whether this hand is in the shoving range at `bb` big blinds
// effective. The ranges widen as the stack shortens, which is the whole point
// of a push/fold chart: with 5 bb behind, folding a hand that wins 40% of the
// time costs more than shoving it.
//
// `firstIn` means nobody has voluntarily put money in yet, so the shove is
// also an attack on the blinds. Heads-up that covers the small blind every
// hand, and it is why the first-in range is so much wider than instinct
// suggests - at 10 bb the small blind that folds is handing over half a big
// blind, which over a match costs far more than the occasional lost all-in.
// Folding most of the small blind at this depth is the single biggest leak a
// short-stacked bot can have.
func (h hand) shove(bb float64, firstIn bool) bool {
	if !firstIn {
		// Shoving over someone else's money needs a real hand, because the
		// blinds are no longer the prize and they are not folding often.
		return h.callShove(bb)
	}
	switch {
	case bb <= 7:
		// Desperate, and the blinds are most of the stack. Roughly three
		// hands in four: every pair, every ten or better, anything close to
		// connected, anything suited.
		return h.pair || h.hi >= 8 || h.suited || (h.hi-h.lo <= 3 && h.lo >= 2)
	case bb <= 11:
		// Short. Roughly three hands in five.
		return h.pair || h.hi == 12 || h.hi == 11 ||
			(h.hi == 10 && h.lo >= 3) || (h.hi == 9 && h.lo >= 5) ||
			(h.suited && (h.hi >= 8 || h.hi-h.lo <= 1))
	case bb <= 13:
		// Getting short. Roughly two hands in five.
		return h.pair || h.hi == 12 ||
			(h.hi == 11 && h.lo >= 4) || (h.hi == 10 && h.lo >= 6) ||
			(h.suited && h.hi >= 9 && h.lo >= 5) ||
			(h.suited && h.hi-h.lo == 1 && h.lo >= 4)
		// Deeper than this is not a push/fold spot at all.
	}
	return false
}

// callShove is tighter than shove, and necessarily so: calling all-in needs a
// hand that is ahead of a shoving range, while shoving only needs fold equity.
func (h hand) callShove(bb float64) bool {
	switch {
	case bb <= 6:
		return h.pair || h.hi == 12 || (h.hi == 11 && h.lo >= 6) || (h.hi == 10 && h.lo >= 9)
	case bb <= 10:
		return (h.pair && h.hi >= 1) || (h.hi == 12 && h.lo >= 3) ||
			(h.hi == 11 && h.lo >= 9) || (h.suited && h.hi == 12)
	default:
		return (h.pair && h.hi >= 4) || (h.hi == 12 && (h.lo >= 9 || h.suited && h.lo >= 10)) ||
			(h.hi == 11 && h.lo == 11)
	}
}

// premium is the deep-stack raising range: eight hands, no more.
func (h hand) premium() bool {
	return (h.pair && h.hi >= 8) || (h.hi == 12 && h.lo >= 10)
}

// playable is the deep-stack "worth a cheap look" range.
func (h hand) playable() bool {
	return h.pair || h.hi == 12 || (h.hi >= 10 && h.lo >= 8) ||
		(h.suited && (h.hi-h.lo <= 1 || h.hi >= 11))
}

// -------------------------------------------------------------- made hands

// madeStrength scores the bot's hand coarsely: 0 nothing, 1 a pair, 2 two
// pair, 3 trips or better, 4 a straight or better. This bot never compares
// hands against each other, only against a threshold, so there are no kickers
// and no tiebreakers anywhere in this file.
//
// Only hands the HOLE CARDS take part in count. A pair on the board belongs to
// everyone at the table and is worth nothing to the bot holding it - crediting
// it is how a short-stacked bot ends up shoving ace-high on a paired board and
// calling off against a hand that actually improved.
func madeStrength(hole, board []string) int {
	count := make(map[int]int)
	suits := make(map[byte]int)
	holeRank := make(map[int]bool)
	holeSuit := make(map[byte]bool)
	mask, boardMask := 0, 0

	for _, c := range hole {
		holeRank[rankOf(c)] = true
		holeSuit[c[1]] = true
	}
	for _, c := range board {
		boardMask |= 1 << uint(rankOf(c))
	}
	for _, c := range append(append([]string{}, hole...), board...) {
		r := rankOf(c)
		count[r]++
		suits[c[1]]++
		mask |= 1 << uint(r)
	}

	// A flush needs one of the bot's own cards in the suit.
	flush := false
	for suit, n := range suits {
		if n >= 5 && holeSuit[suit] {
			flush = true
		}
	}
	// A straight counts if the hole cards made it better than the board's own.
	straight := straightHigh(mask) >= 0 && straightHigh(mask) > straightHigh(boardMask)

	pairs, trips, quads := 0, 0, 0
	for r, n := range count {
		if !holeRank[r] {
			continue
		}
		switch n {
		case 4:
			quads++
		case 3:
			trips++
		case 2:
			pairs++
		}
	}

	if quads > 0 || (trips > 0 && pairs > 0) || flush || straight {
		return 4
	}
	if trips > 0 {
		return 3
	}
	if pairs >= 2 {
		return 2
	}
	if pairs == 1 {
		return 1
	}
	return 0
}

// straightHigh returns the highest rank completing a 5-card run, or -1. The
// wheel A-2-3-4-5 returns 3, since the ace plays low there.
func straightHigh(mask int) int {
	for high := 12; high >= 4; high-- {
		need := 0b11111 << uint(high-4)
		if mask&need == need {
			return high
		}
	}
	const wheel = (1 << 12) | 0b1111
	if mask&wheel == wheel {
		return 3
	}
	return -1
}

// ---------------------------------------------------------------- the bot

type bot struct {
	me    int
	seats int
}

// effectiveBB is the shortest live stack at the table in big blinds, counting
// chips already committed this hand. Shoving someone off 200 chips when you
// both have 20,000 behind is not a shove, so this is the number that decides
// whether the match is a push/fold match at all.
func (b *bot) effectiveBB(m *message) float64 {
	if m.BigBlind == 0 {
		return 100
	}
	shortest := int64(-1)
	for _, s := range m.Seats {
		if s.Status != "active" && s.Status != "allin" {
			continue
		}
		total := s.Stack + s.Committed
		if shortest < 0 || total < shortest {
			shortest = total
		}
	}
	if shortest < 0 {
		return 100
	}
	return float64(shortest) / float64(m.BigBlind)
}

func (b *bot) decide(m *message) reply {
	r := reply{Type: "action", ID: m.ID}
	h := classify(m.Hole)
	depth := b.effectiveBB(m)

	// How much of the bot's own stack the outstanding bet would take. Anything
	// near all-in is treated as a shove regardless of what it is called.
	var mine seat
	for _, s := range m.Seats {
		if s.Seat == m.Me {
			mine = s
		}
	}
	facingShove := m.ToCall > 0 && float64(m.ToCall) >= 0.75*float64(mine.Stack)

	// Nobody has voluntarily bet yet. The blinds are posted by the engine and
	// never appear in `hand_log`, so an empty log of aggression means the pot
	// is still just the blinds and is there to be taken.
	firstIn := true
	for _, a := range m.HandLog {
		if a.Action == "bet" || a.Action == "raise" || a.Action == "allin" {
			firstIn = false
		}
	}

	if depth <= 13 {
		return b.shallow(m, r, h, depth, facingShove, firstIn)
	}
	return b.deep(m, r, h, facingShove, firstIn)
}

// shallow: all-in or fold, with no sizes in between.
func (b *bot) shallow(m *message, r reply, h hand, depth float64, facingShove, firstIn bool) reply {
	made := madeStrength(m.Hole, m.Board)
	inRange := h.shove(depth, firstIn)
	if len(m.Board) > 0 {
		// Postflop at this depth there is one bet left in the stack, so a hand
		// worth playing is a hand worth playing for all of it.
		inRange = made >= 1
	}

	if m.ToCall == 0 {
		if inRange && m.MinRaiseTo > 0 {
			r.Action = "allin"
			return r
		}
		r.Action = "check"
		return r
	}

	callRange := h.callShove(depth)
	if len(m.Board) > 0 {
		callRange = made >= 1
	}
	if facingShove {
		if callRange {
			r.Action = "call"
		} else {
			r.Action = "fold"
		}
		return r
	}
	// A small bet into a shallow stack. Shoving over it is the whole plan.
	if inRange && m.MinRaiseTo > 0 {
		r.Action = "allin"
		return r
	}
	if callRange {
		r.Action = "call"
		return r
	}
	r.Action = "fold"
	return r
}

// deep: small pots, narrow raises, no bluffs.
func (b *bot) deep(m *message, r reply, h hand, facingShove, firstIn bool) reply {
	made := madeStrength(m.Hole, m.Board)
	preflop := len(m.Board) == 0
	onButton := m.Button == m.Me
	strong := made >= 2 || (preflop && h.premium())

	if m.ToCall == 0 {
		// Value, or a steal: heads-up the button posts the small blind and acts
		// first preflop, so first-in on the button is the cheapest pot in the
		// game to attack. Checking it back every hand is not caution, it is a
		// donation.
		steal := preflop && firstIn && onButton && h.playable()
		if (strong || steal) && m.MinRaiseTo > 0 {
			return b.smallWager(m, r)
		}
		r.Action = "check"
		return r
	}

	if facingShove {
		// Calling off a deep stack needs a hand that beats a real range.
		if made >= 3 || (preflop && h.pair && h.hi >= 9) {
			r.Action = "call"
		} else {
			r.Action = "fold"
		}
		return r
	}

	// The price of continuing: the share of the final pot this call costs. Call
	// it break-even equity - the hand has to win this often to be worth paying.
	price := float64(m.ToCall) / float64(m.Pot+m.ToCall)
	switch {
	case strong:
		r.Action = "call"
	case price <= 0.34 && (h.playable() || made >= 1):
		r.Action = "call"
	case price <= 0.27 && preflop:
		// Completing the small blind, or close to it. At better than 3-to-1
		// almost any two cards show a profit against a range this wide.
		r.Action = "call"
	default:
		r.Action = "fold"
	}
	return r
}

// smallWager keeps the pot small on purpose: half of it, clamped legal. `bet`
// and `raise` are not interchangeable - betting into a live bet is a Tier 2
// violation (AGENT_SPEC.md 5.2) - so the verb follows CurrentBet.
func (b *bot) smallWager(m *message, r reply) reply {
	r.Action = "bet"
	if m.CurrentBet > 0 {
		r.Action = "raise"
	}
	amount := m.CurrentBet + m.Pot/2
	if amount < m.MinRaiseTo {
		amount = m.MinRaiseTo
	}
	if amount > m.MaxRaiseTo {
		amount = m.MaxRaiseTo
	}
	r.Amount = &amount
	return r
}

func main() {
	b := &bot{}
	in := bufio.NewScanner(os.Stdin)
	// Engine messages carry a full seat table and hand log, so the default
	// 64 KiB line limit is generous but worth raising rather than guessing.
	in.Buffer(make([]byte, 0, 64*1024), 4*1024*1024)

	for in.Scan() {
		line := strings.TrimSpace(in.Text())
		if line == "" {
			continue
		}
		var m message
		if err := json.Unmarshal([]byte(line), &m); err != nil {
			// Never crash on a line we cannot read; the engine is the authority.
			logf("unreadable line: %v", err)
			continue
		}

		switch m.Type {
		case "entry":
			b.me, b.seats = m.Me, m.NSeats
			logf("seat %d of %d, stack %d, bb %d", m.Me, m.NSeats, m.StartingStack, m.BigBlind)
			send(reply{Type: "ready", ID: m.ID, Name: "go_pushfold", Author: "house", Lang: "go"})
		case "action_request":
			send(b.decide(&m))
		case "shutdown":
			logf("shutting down")
			return
		}
		// hand_start and hand_end expect NO reply. Unknown types are ignored.
	}
}
