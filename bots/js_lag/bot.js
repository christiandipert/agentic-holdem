#!/usr/bin/env node
// js_lag - a loose-aggressive bot for the Agentic Poker Arena.
//
// Strategy, in one line: play a wide range of hands, bet often, and decide
// *when* to bluff with a coin flip rather than with the cards.
//
// How it decides
// --------------
// Three different machines, one per phase of the hand.
//
//   Preflop - a RANGE, not a number. Every one of the 169 starting-hand
//   classes is ranked below, best first. The bot asks only "what percentile is
//   this hand?" and compares that to a threshold that depends on position and
//   on whether anyone has raised. This is how humans actually play preflop, and
//   it is a different method from the Monte Carlo rollouts in cpp_equity and
//   py_tight - three bots, three ways to value a hand, all competing in the
//   same arena.
//
//   Postflop - a HEURISTIC. Score the made hand by category, then add for
//   draws: four to a flush is worth a lot, an open-ended straight somewhat
//   less, a gutshot little. No simulation; a table of adjustments.
//
//   Two corrections keep that honest. A hand the hole cards take no part in is
//   worth almost nothing, because everyone at the table has it - a pair on the
//   board is not a pair, and a flush on the board is not a flush. And draws are
//   only added to hands that are behind: a made straight does not need outs,
//   and crediting it with some is how a heuristic ends up valuing it above a
//   flush.
//
//   Bluffing - a COIN FLIP. As the pre-flop aggressor this bot continuation-bets
//   a fixed fraction of the time whatever it holds. A bot whose bets always
//   mean strength is trivially readable, and a bot that bluffs on a schedule
//   you can derive from the board is barely better. The flip comes from the
//   seed the engine supplies (AGENT_SPEC.md 4.5), so the bluffs are
//   unpredictable to an opponent but identical on a replay of the same match.
//
// Where the rankings came from
// ----------------------------
// The order below is heads-up all-in equity against one random hand, measured
// at 300,000 Monte Carlo samples per class. It is not copied from a chart: see
// "The preflop equity table" in bots/README.md for the program that produced it.
// AA wins 85.2% of the time, 32o wins 32.4%, and the ordering in between is
// what the numbers say rather than what folklore says - note that 22 sits a
// little past the halfway mark, below Q2s.
//
// Assumptions where the brief is open
// -----------------------------------
//   * "Loose-aggressive" is calibrated for heads-up, where the button should
//     play most hands. The thresholds tighten as seats are added, since a wide
//     range stops being profitable against four opponents.
//   * Position is read from `button` and `street`: heads-up the button acts
//     first preflop and last on every later street (AGENT_SPEC.md 7.3), so
//     "in position" means something different before and after the flop.
//
// Run: node bot.js      (nothing to build)

'use strict';

const PROTOCOL_VERSION = 1;
const RANKS = '23456789TJQKA';
const SUITS = 'shdc';

// The 169 starting-hand classes, strongest first. See the header.
const PREFLOP_ORDER = ('AA,KK,QQ,JJ,TT,99,88,AKs,77,AQs,AKo,AJs,ATs,AQo,AJo,KQs,66,A9s,KJs,ATo,A8s,' +
  'KTs,KQo,A7s,KJo,A9o,55,QJs,A8o,K9s,A6s,A5s,KTo,QTs,A4s,A7o,K8s,QJo,A3s,K9o,Q9s,A5o,A6o,JTs,K7s,' +
  'QTo,A2s,44,A4o,K6s,Q8s,K8o,A3o,K5s,J9s,Q9o,K7o,JTo,A2o,K4s,Q7s,K6o,J8s,T9s,K3s,Q6s,33,Q8o,K5o,' +
  'J9o,K2s,Q5s,K4o,T8s,J7s,Q7o,Q4s,T9o,J8o,K3o,Q6o,Q3s,98s,T7s,J6s,K2o,Q5o,22,Q2s,J5s,T8o,J7o,97s,' +
  'Q4o,J4s,T6s,J3s,Q3o,98o,87s,T7o,J6o,J2s,96s,Q2o,T5s,J5o,T4s,86s,97o,J4o,T6o,95s,T3s,76s,J3o,87o,' +
  'T2s,85s,96o,J2o,T5o,94s,75s,T4o,86o,93s,65s,95o,84s,T3o,92s,76o,74s,T2o,85o,54s,64s,83s,94o,75o,' +
  '82s,73s,93o,65o,53s,63s,84o,92o,43s,74o,72s,64o,54o,52s,62s,83o,42s,82o,73o,53o,63o,32s,43o,72o,' +
  '52o,62o,42o,32o').split(',');

const PERCENTILE = new Map(PREFLOP_ORDER.map((h, i) => [h, (i + 0.5) / PREFLOP_ORDER.length]));

// ---------------------------------------------------------------- helpers

function send(msg) {
  // One JSON object per line. process.stdout.write to a pipe is synchronous on
  // POSIX, so this is the flush the spec asks for.
  process.stdout.write(JSON.stringify(msg) + '\n');
}

function log(...parts) {
  process.stderr.write('js_lag: ' + parts.join(' ') + '\n');
}

/** mulberry32: a small, fast PRNG. Seeded by the engine, never by the clock. */
function mulberry32(seed) {
  let a = seed >>> 0;
  return function () {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const rankOf = (c) => RANKS.indexOf(c[0]);
const suitOf = (c) => SUITS.indexOf(c[1]);

/** The 169-class name of a two-card hand: "AKs", "T9o", "77". */
function handClass(hole) {
  const a = rankOf(hole[0]);
  const b = rankOf(hole[1]);
  const hi = RANKS[Math.max(a, b)];
  const lo = RANKS[Math.min(a, b)];
  if (a === b) return hi + lo;
  return hi + lo + (hole[0][1] === hole[1][1] ? 's' : 'o');
}

// --------------------------------------------------------------- postflop

/** Made-hand category 0 (high card) to 8 (straight flush), plus tiebreakers. */
function evaluate(cards) {
  const count = new Array(13).fill(0);
  const suited = [[], [], [], []];
  let mask = 0;
  for (const c of cards) {
    const r = rankOf(c);
    count[r]++;
    suited[suitOf(c)].push(r);
    mask |= 1 << r;
  }
  for (const ranks of suited) {
    if (ranks.length >= 5) {
      let sm = 0;
      for (const r of ranks) sm |= 1 << r;
      const sf = straightHigh(sm);
      if (sf >= 0) return { cat: 8, top: sf };
      return { cat: 5, top: Math.max(...ranks) };
    }
  }
  const present = [];
  for (let r = 12; r >= 0; r--) if (count[r]) present.push(r);
  const groups = present.map((r) => [count[r], r]).sort((x, y) => y[0] - x[0] || y[1] - x[1]);
  const st = straightHigh(mask);

  if (groups[0][0] === 4) return { cat: 7, top: groups[0][1] };
  if (groups[0][0] === 3 && groups.length > 1 && groups[1][0] >= 2) return { cat: 6, top: groups[0][1] };
  if (st >= 0) return { cat: 4, top: st };
  if (groups[0][0] === 3) return { cat: 3, top: groups[0][1] };
  if (groups[0][0] === 2 && groups.length > 1 && groups[1][0] === 2) return { cat: 2, top: groups[0][1] };
  if (groups[0][0] === 2) return { cat: 1, top: groups[0][1] };
  return { cat: 0, top: present[0] };
}

/** Highest rank completing a 5-card run, or -1. The wheel returns 3. */
function straightHigh(mask) {
  for (let high = 12; high >= 4; high--) {
    const need = 0b11111 << (high - 4);
    if ((mask & need) === need) return high;
  }
  const WHEEL = (1 << 12) | 0b1111;
  return (mask & WHEEL) === WHEEL ? 3 : -1;
}

/** Outs-style draw bonus: how much a hand that is behind might improve. */
function drawBonus(hole, board) {
  const all = hole.concat(board);
  if (board.length >= 5) return 0; // no cards left to come

  let bonus = 0;
  const bySuit = [0, 0, 0, 0];
  for (const c of all) bySuit[suitOf(c)]++;
  // Four to a flush with at least one card still to come.
  if (Math.max(...bySuit) === 4) bonus += board.length === 3 ? 0.17 : 0.1;

  let mask = 0;
  for (const c of all) mask |= 1 << rankOf(c);
  let gutshot = false;
  let open = false;
  for (let r = 0; r <= 12; r++) {
    if (mask & (1 << r)) continue;
    if (straightHigh(mask | (1 << r)) >= 0) {
      // One card makes a straight. Two such cards means the draw is open-ended.
      if (gutshot) open = true;
      gutshot = true;
    }
  }
  if (open) bonus += board.length === 3 ? 0.14 : 0.08;
  else if (gutshot) bonus += board.length === 3 ? 0.06 : 0.03;
  return bonus;
}

/** 0..1 hand strength: made-hand category, with a top-pair adjustment, plus draws. */
function strength(hole, board) {
  const made = evaluate(hole.concat(board));
  const base = [0.1, 0.3, 0.58, 0.78, 0.86, 0.91, 0.96, 0.99, 0.995][made.cat];
  let score = base;

  // Playing the board: if the five community cards already make this exact
  // hand, the hole cards contributed nothing and so has everyone else. Worth
  // about as much as a weak pair, and never worth betting.
  if (board.length >= 3) {
    const boardAlone = evaluate(board);
    if (boardAlone.cat === made.cat && boardAlone.top === made.top) {
      return Math.min(0.2, score);
    }
  }

  if (made.cat === 1) {
    // A pair is worth very different amounts depending on which pair it is.
    const boardRanks = board.map(rankOf);
    const topBoard = boardRanks.length ? Math.max(...boardRanks) : -1;
    const mine = hole.map(rankOf);
    if (mine[0] === mine[1] && mine[0] > topBoard) score = 0.52;      // overpair
    else if (made.top === topBoard) score = 0.42;                      // top pair
    else if (made.top > topBoard) score = 0.4;                         // pocket pair above board
    else score = 0.24;                                                 // middle or bottom pair
  }
  // Outs only matter to a hand that needs them. A made straight or better is
  // not drawing to anything, and `drawBonus` would happily tell it otherwise:
  // once a straight is complete, every missing rank "completes" one.
  if (made.cat >= 2) {
    return score;
  }
  return Math.min(0.99, score + drawBonus(hole, board));
}

// -------------------------------------------------------------------- bot

class Bot {
  constructor() {
    this.rand = mulberry32(1);
    this.me = 0;
    this.seats = 2;
    this.bb = 100;
  }

  entry(msg) {
    // The seed is a u64 on the wire; mulberry32 wants 32 bits, and mixing the
    // halves keeps both ends of the seed meaningful.
    const seed = Number(msg.rng_seed || 1);
    this.rand = mulberry32((seed ^ Math.floor(seed / 4294967296)) >>> 0);
    this.me = msg.me;
    this.seats = msg.n_seats || 2;
    this.bb = msg.big_blind;
    log(`seat ${this.me} of ${this.seats}, stack ${msg.starting_stack}, bb ${this.bb}`);
  }

  /** Acting last is worth a lot; heads-up the button flips sides after preflop. */
  inPosition(msg) {
    const onButton = msg.button === this.me;
    if (this.seats !== 2) return onButton;
    return msg.street === 'preflop' ? !onButton : onButton;
  }

  decide(msg) {
    const { to_call: toCall, pot, min_raise_to: minRaise, max_raise_to: maxRaise } = msg;
    const raises = msg.hand_log.filter(
      (a) => a.seat !== this.me && ['bet', 'raise', 'allin'].includes(a.action)
    ).length;
    const myRaisesThisStreet = msg.hand_log.filter(
      (a) => a.seat === this.me && a.street === msg.street && ['bet', 'raise', 'allin'].includes(a.action)
    ).length;

    const value = msg.board.length
      ? strength(msg.hole, msg.board)
      : 1 - PERCENTILE.get(handClass(msg.hole));   // 1.0 = AA, 0.0 = 32o

    const breakEven = toCall > 0 ? toCall / (pot + toCall) : 0;
    const position = this.inPosition(msg) ? 0.06 : 0;

    if (msg.board.length === 0) return this.preflop(msg, value, raises, position);

    // Postflop. Bet big hands, bet draws, and bluff on a schedule nobody can read.
    const bluffing = raises === 0 && this.rand() < (this.inPosition(msg) ? 0.42 : 0.22);
    const bar = 0.62 + 0.12 * myRaisesThisStreet - position;

    if (toCall === 0) {
      if (minRaise > 0 && (value > bar - 0.18 || bluffing)) {
        return this.wager(msg, value, pot, minRaise, maxRaise);
      }
      return ['check', null];
    }
    if (minRaise > 0 && value > bar) return this.wager(msg, value, pot, minRaise, maxRaise);
    // Bigger bets demand more: facing a pot-sized bet is a stronger claim than
    // facing a probe, so the margin over break-even scales with the price.
    const betFraction = toCall / Math.max(pot - toCall, 1);
    if (value >= breakEven + 0.02 + 0.16 * Math.min(betFraction, 1.5) - position) return ['call', null];
    return ['fold', null];
  }

  /** Ranges, not numbers: open wide, three-bet narrow, fold the rest. */
  preflop(msg, value, raises, position) {
    const { to_call: toCall, pot, min_raise_to: minRaise, max_raise_to: maxRaise } = msg;
    // Heads-up the button should open most hands; each extra seat means another
    // player who can wake up with a better one, so the range tightens.
    const crowding = 0.06 * (this.seats - 2);

    if (raises === 0) {
      // Nobody has raised. Open wide, especially in position.
      const openBar = 0.26 - position * 2 + crowding;
      if (minRaise > 0 && value > openBar) return this.wager(msg, value, pot, minRaise, maxRaise);
      return toCall === 0 ? ['check', null] : ['call', null];
    }

    // Facing a raise: three-bet the top of the range, call a wide band, fold out.
    const threeBetBar = 0.86 - position + crowding;
    if (minRaise > 0 && value > threeBetBar && raises < 3) {
      return this.wager(msg, value, pot, minRaise, maxRaise);
    }
    const breakEven = toCall > 0 ? toCall / (pot + toCall) : 0;
    const callBar = Math.max(0.42 + crowding + 0.1 * (raises - 1), breakEven + 0.08);
    if (value > callBar) return toCall === 0 ? ['check', null] : ['call', null];
    return toCall === 0 ? ['check', null] : ['fold', null];
  }

  /**
   * Size by strength, then clamp into the legal window. `bet` and `raise` are
   * not interchangeable - betting into a live bet is a Tier 2 violation
   * (AGENT_SPEC.md 5.2) - so the verb follows `current_bet`.
   */
  wager(msg, value, pot, minRaise, maxRaise) {
    const fraction = value > 0.9 ? 1.1 : value > 0.6 ? 0.75 : 0.55;
    let target = msg.current_bet + Math.round(fraction * pot);
    target = Math.max(minRaise, Math.min(target, maxRaise));
    return [msg.current_bet === 0 ? 'bet' : 'raise', target];
  }
}

// ------------------------------------------------------------------- main

function main() {
  const bot = new Bot();
  let buffer = '';

  process.stdin.setEncoding('utf8');
  process.stdin.on('data', (chunk) => {
    buffer += chunk;
    // A chunk is not a line: it can split one message or carry three. Keep the
    // trailing partial line in the buffer until its newline arrives.
    let nl;
    while ((nl = buffer.indexOf('\n')) >= 0) {
      const line = buffer.slice(0, nl).trim();
      buffer = buffer.slice(nl + 1);
      if (line) handle(bot, line);
    }
  });
  process.stdin.on('end', () => process.exit(0));
}

function handle(bot, line) {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch (err) {
    log('unreadable line:', err.message);
    return;
  }

  switch (msg.type) {
    case 'entry':
      bot.entry(msg);
      send({ v: PROTOCOL_VERSION, type: 'ready', id: msg.id,
             name: 'js_lag', author: 'house', language: 'javascript' });
      break;
    case 'action_request': {
      const [action, amount] = bot.decide(msg);
      const reply = { v: PROTOCOL_VERSION, type: 'action', id: msg.id, action };
      if (amount !== null) reply.amount = amount;
      send(reply);
      break;
    }
    case 'shutdown':
      log('shutting down');
      process.exit(0);
      break;
    default:
      // hand_start and hand_end expect no reply. Unknown types are ignored,
      // which is what keeps this bot working when the engine adds messages.
      break;
  }
}

main();
