// java_nit - the rock of the Agentic Poker Arena.
//
// Strategy, in one line: play almost nothing, and bet it when you do.
//
// Why a bot this tight exists
// ---------------------------
// Every other house bot is some flavour of aggressive, which makes them hard to
// read as a group: when two loose bots meet, variance drowns the signal. This
// one is the control. It folds roughly nine hands in ten, never bluffs, and
// puts chips in only with a hand it would be happy to show. That makes it a
// fixed yardstick - a bot that cannot beat java_nit is not winning because it
// is aggressive, it is losing because it is wrong - and it makes the engine's
// fold path get a serious workout.
//
// It is also, deliberately, the simplest strong-ish bot here: a decision table,
// no simulation, no randomness, no opponent modelling. Heads-up it loses slowly
// by folding its blinds away, which is exactly the lesson - at a table of two,
// patience is not a strategy. Against four opponents the same ranges are much
// closer to correct.
//
// How it decides
// --------------
//   Preflop - a fixed list. PREMIUM raises and re-raises, STRONG opens and
//   calls one raise, everything else folds. The lists are written out as hand
//   classes, so you can read the whole range off the source.
//
//   Postflop - a fixed table on made-hand category only. Two pair or better is
//   a value bet; top pair is worth one bet and a call; anything less checks and
//   folds. Draws are worth nothing to this bot: it does not pay to chase.
//
//   Only hands the hole cards take part in count. A double-paired board gives
//   everyone two pair, and a bot that reads that as its own hand will value-bet
//   and call off with nothing at all - which is the opposite of what a nit is
//   for.
//
//   Bet sizing - two thirds of the pot, every time. No sizing tells, because
//   there is nothing to hide.
//
// Assumptions where the brief is open
// -----------------------------------
//   * "Top pair" means the bot's pair matches the highest board card. Pairs
//     below the top card on the board are treated as weak, which is harsh on a
//     board like K-7-2 holding 77 but keeps the table honest to read.
//   * A straight counts only when the hole cards improve on whatever straight
//     the board already makes. That is slightly conservative - it misses the
//     case where the bot holds a higher card inside the same run - and erring
//     towards folding is the right direction for this bot.
//   * Ranges do not widen when short-stacked. A nit that starts shoving is no
//     longer a control, and a push/fold specialist already exists (go_pushfold).
//
// Build: make      (or: javac Nit.java)
// Run:   java -cp bots/java_nit Nit

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

public class Nit {
    static final int PROTOCOL_VERSION = 1;
    static final String RANKS = "23456789TJQKA";

    // Raise, and re-raise a raise. Roughly the top 5% of hands.
    static final Set<String> PREMIUM = new HashSet<>(Arrays.asList(
            "AA", "KK", "QQ", "JJ", "TT", "AKs", "AKo", "AQs"));

    // Open if nobody has, call a single raise. Roughly the next 7%.
    static final Set<String> STRONG = new HashSet<>(Arrays.asList(
            "99", "88", "77", "AQo", "AJs", "ATs", "KQs", "AJo", "KQo", "KJs", "QJs", "JTs"));

    public static void main(String[] args) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        Nit bot = new Nit();
        String line;
        while ((line = in.readLine()) != null) {
            if (line.trim().isEmpty()) continue;
            Object parsed;
            try {
                parsed = Json.parse(line);
            } catch (RuntimeException e) {
                System.err.println("java_nit: unreadable line: " + e.getMessage());
                continue;
            }
            if (!(parsed instanceof Map)) continue;
            @SuppressWarnings("unchecked")
            Map<String, Object> msg = (Map<String, Object>) parsed;
            String type = Json.str(msg.get("type"), "");
            long id = Json.num(msg.get("id"), 0);

            if ("entry".equals(type)) {
                bot.me = (int) Json.num(msg.get("me"), 0);
                bot.seats = (int) Json.num(msg.get("n_seats"), 2);
                System.err.println("java_nit: seat " + bot.me + " of " + bot.seats
                        + ", stack " + Json.num(msg.get("starting_stack"), 0));
                send("\"type\":\"ready\",\"id\":" + id
                        + ",\"name\":\"java_nit\",\"author\":\"house\",\"language\":\"java\"");
            } else if ("action_request".equals(type)) {
                send("\"type\":\"action\",\"id\":" + id + "," + bot.decide(msg));
            } else if ("shutdown".equals(type)) {
                System.err.println("java_nit: shutting down");
                break;
            }
            // hand_start and hand_end expect NO reply. Unknown types are ignored.
        }
    }

    int me = 0;
    int seats = 2;

    // One JSON object per line, flushed. A buffered line looks exactly like a
    // bot that never answered.
    static void send(String body) {
        System.out.println("{\"v\":" + PROTOCOL_VERSION + "," + body + "}");
        System.out.flush();
    }

    String decide(Map<String, Object> msg) {
        List<String> hole = Json.strings(msg.get("hole"));
        List<String> board = Json.strings(msg.get("board"));
        long pot = Json.num(msg.get("pot"), 0);
        long toCall = Json.num(msg.get("to_call"), 0);
        long currentBet = Json.num(msg.get("current_bet"), 0);
        long minRaise = Json.num(msg.get("min_raise_to"), 0);
        long maxRaise = Json.num(msg.get("max_raise_to"), 0);

        int raisesAgainst = 0;
        int myRaisesThisStreet = 0;
        String street = Json.str(msg.get("street"), "");
        for (Object o : Json.list(msg.get("hand_log"))) {
            @SuppressWarnings("unchecked")
            Map<String, Object> a = (Map<String, Object>) o;
            String act = Json.str(a.get("action"), "");
            if (!act.equals("bet") && !act.equals("raise") && !act.equals("allin")) continue;
            if (Json.num(a.get("seat"), -1) == me) {
                if (street.equals(Json.str(a.get("street"), ""))) myRaisesThisStreet++;
            } else {
                raisesAgainst++;
            }
        }

        if (board.isEmpty()) return preflop(hole, raisesAgainst, toCall, pot, currentBet, minRaise, maxRaise);
        return postflop(hole, board, raisesAgainst, myRaisesThisStreet, toCall, pot, currentBet, minRaise, maxRaise);
    }

    String preflop(List<String> hole, int raisesAgainst, long toCall, long pot,
                   long currentBet, long minRaise, long maxRaise) {
        String cls = handClass(hole);
        boolean premium = PREMIUM.contains(cls);
        boolean strong = STRONG.contains(cls);

        if (premium) {
            // Re-raise, but stop escalating once the pot is already huge - a
            // fourth raise from an opponent means they have one of the eight
            // hands this bot is holding, and a coin flip for stacks is not what
            // a nit is for.
            if (minRaise > 0 && raisesAgainst < 3) return wager(0.67, pot, currentBet, minRaise, maxRaise);
            return toCall == 0 ? check() : "\"action\":\"call\"";
        }
        if (strong) {
            if (raisesAgainst == 0 && minRaise > 0) return wager(0.67, pot, currentBet, minRaise, maxRaise);
            if (raisesAgainst == 1 && toCall > 0 && toCall * 5 <= pot + toCall) return "\"action\":\"call\"";
            return toCall == 0 ? check() : "\"action\":\"fold\"";
        }
        return toCall == 0 ? check() : "\"action\":\"fold\"";
    }

    String postflop(List<String> hole, List<String> board, int raisesAgainst, int myRaisesThisStreet,
                    long toCall, long pot, long currentBet, long minRaise, long maxRaise) {
        int category = category(hole, board);
        boolean topPair = category == 1 && pairsTheTopCard(hole, board);
        boolean value = category >= 2;                 // two pair or better
        boolean monster = category >= 3;               // trips or better

        if (toCall == 0) {
            if ((value || topPair) && minRaise > 0 && myRaisesThisStreet < 3) {
                return wager(0.67, pot, currentBet, minRaise, maxRaise);
            }
            return check();
        }
        if (monster && minRaise > 0 && raisesAgainst < 3) return wager(0.67, pot, currentBet, minRaise, maxRaise);
        if (value) return "\"action\":\"call\"";
        // Top pair is worth one call for a reasonable price and nothing more.
        if (topPair && toCall * 3 <= pot) return "\"action\":\"call\"";
        return "\"action\":\"fold\"";
    }

    static String check() {
        return "\"action\":\"check\"";
    }

    /** Two thirds of the pot, clamped into the legal window. */
    static String wager(double fraction, long pot, long currentBet, long minRaise, long maxRaise) {
        long target = currentBet + (long) (fraction * pot);
        target = Math.max(minRaise, Math.min(target, maxRaise));
        // `bet` and `raise` are not interchangeable: betting into a live bet is
        // a Tier 2 violation (AGENT_SPEC.md 5.2).
        String verb = currentBet == 0 ? "bet" : "raise";
        return "\"action\":\"" + verb + "\",\"amount\":" + target;
    }

    // ------------------------------------------------------------ cards

    static int rankOf(String card) {
        return RANKS.indexOf(card.charAt(0));
    }

    /** The 169-class name of a two-card hand: "AKs", "T9o", "77". */
    static String handClass(List<String> hole) {
        int a = rankOf(hole.get(0));
        int b = rankOf(hole.get(1));
        char hi = RANKS.charAt(Math.max(a, b));
        char lo = RANKS.charAt(Math.min(a, b));
        if (a == b) return "" + hi + lo;
        boolean suited = hole.get(0).charAt(1) == hole.get(1).charAt(1);
        return "" + hi + lo + (suited ? "s" : "o");
    }

    /**
     * Made-hand category: 0 high card, 1 pair, 2 two pair, 3 trips,
     * 4 straight, 5 flush, 6 full house, 7 quads, 8 straight flush.
     *
     * This bot never needs to break a tie - it compares its own hand against a
     * threshold, never against an opponent's - so the category alone is enough
     * and there are no kickers anywhere in this file.
     *
     * Only hands the HOLE CARDS take part in are counted. A pair, or a flush,
     * sitting entirely on the board belongs to every player at the table and is
     * worth nothing to the one holding it.
     */
    static int category(List<String> hole, List<String> board) {
        int[] count = new int[13];
        Map<Character, Integer> suits = new HashMap<>();
        Set<Integer> holeRanks = new HashSet<>();
        Set<Character> holeSuits = new HashSet<>();
        int mask = 0;
        int boardMask = 0;

        for (String c : hole) {
            holeRanks.add(rankOf(c));
            holeSuits.add(c.charAt(1));
        }
        for (String c : board) {
            boardMask |= 1 << rankOf(c);
        }
        List<String> all = new ArrayList<>(hole);
        all.addAll(board);
        for (String c : all) {
            count[rankOf(c)]++;
            suits.merge(c.charAt(1), 1, Integer::sum);
            mask |= 1 << rankOf(c);
        }

        // A flush needs one of the bot's own cards in the suit.
        boolean flush = suits.entrySet().stream()
                .anyMatch(e -> e.getValue() >= 5 && holeSuits.contains(e.getKey()));
        // A straight counts if the hole cards made it better than the board's own.
        boolean straight = straightHigh(mask) >= 0 && straightHigh(mask) > straightHigh(boardMask);

        if (flush && straight) {
            // A flush and a straight in the same seven cards is usually two
            // different hands, so this is approximate - and it only ever
            // over-rates, which for a bot that folds this much is harmless.
            return 8;
        }
        int pairs = 0, trips = 0, quads = 0;
        for (int r = 0; r < 13; r++) {
            if (!holeRanks.contains(r)) {
                continue;
            }
            if (count[r] == 4) quads++;
            else if (count[r] == 3) trips++;
            else if (count[r] == 2) pairs++;
        }
        if (quads > 0) return 7;
        if (trips > 0 && (pairs > 0 || trips > 1)) return 6;
        if (flush) return 5;
        if (straight) return 4;
        if (trips > 0) return 3;
        if (pairs >= 2) return 2;
        if (pairs == 1) return 1;
        return 0;
    }

    /** Does the bot's pair match the highest card on the board? */
    static boolean pairsTheTopCard(List<String> hole, List<String> board) {
        int top = -1;
        for (String c : board) top = Math.max(top, rankOf(c));
        int a = rankOf(hole.get(0));
        int b = rankOf(hole.get(1));
        if (a == b) return a >= top;                        // pocket pair over the board
        return a == top || b == top;
    }

    static int straightHigh(int mask) {
        for (int high = 12; high >= 4; high--) {
            int need = 0b11111 << (high - 4);
            if ((mask & need) == need) return high;
        }
        int wheel = (1 << 12) | 0b1111;
        return (mask & wheel) == wheel ? 3 : -1;
    }

    // ------------------------------------------------------------- JSON

    /**
     * A recursive-descent reader for the subset of JSON the engine emits.
     * Objects become Map, arrays List, numbers Double, strings String.
     */
    static final class Json {
        private final String s;
        private int i;

        private Json(String s) {
            this.s = s;
        }

        static Object parse(String text) {
            Json p = new Json(text);
            p.ws();
            return p.value();
        }

        private void ws() {
            while (i < s.length() && Character.isWhitespace(s.charAt(i))) i++;
        }

        private boolean eat(char c) {
            ws();
            if (i < s.length() && s.charAt(i) == c) {
                i++;
                return true;
            }
            return false;
        }

        private Object value() {
            ws();
            if (i >= s.length()) return null;
            char c = s.charAt(i);
            if (c == '{') return object();
            if (c == '[') return array();
            if (c == '"') return string();
            if (c == 't') { i += 4; return Boolean.TRUE; }
            if (c == 'f') { i += 5; return Boolean.FALSE; }
            if (c == 'n') { i += 4; return null; }
            return number();
        }

        private Map<String, Object> object() {
            Map<String, Object> m = new HashMap<>();
            eat('{');
            if (eat('}')) return m;
            do {
                ws();
                String key = string();
                eat(':');
                m.put(key, value());
            } while (eat(','));
            eat('}');
            return m;
        }

        private List<Object> array() {
            List<Object> out = new ArrayList<>();
            eat('[');
            if (eat(']')) return out;
            do {
                out.add(value());
            } while (eat(','));
            eat(']');
            return out;
        }

        private String string() {
            StringBuilder b = new StringBuilder();
            if (!eat('"')) return "";
            while (i < s.length() && s.charAt(i) != '"') {
                char c = s.charAt(i);
                if (c == '\\' && i + 1 < s.length()) {
                    i++;
                    char e = s.charAt(i);
                    if (e == 'n') b.append('\n');
                    else if (e == 't') b.append('\t');
                    else if (e == 'u') i += 4;            // engine emits none
                    else b.append(e);
                    i++;
                } else {
                    b.append(c);
                    i++;
                }
            }
            i++;
            return b.toString();
        }

        private Double number() {
            int start = i;
            while (i < s.length() && "+-.eE0123456789".indexOf(s.charAt(i)) >= 0) i++;
            if (i == start) return null;
            return Double.valueOf(s.substring(start, i));
        }

        // Accessors that never throw on a missing or surprising field: a bot
        // that dies on an unexpected message is worse than one that folds.
        static long num(Object o, long fallback) {
            return o instanceof Double ? (long) (double) (Double) o : fallback;
        }

        static String str(Object o, String fallback) {
            return o instanceof String ? (String) o : fallback;
        }

        static List<Object> list(Object o) {
            @SuppressWarnings("unchecked")
            List<Object> l = o instanceof List ? (List<Object>) o : new ArrayList<>();
            return l;
        }

        static List<String> strings(Object o) {
            List<String> out = new ArrayList<>();
            for (Object x : list(o)) if (x instanceof String) out.add((String) x);
            return out;
        }
    }
}
