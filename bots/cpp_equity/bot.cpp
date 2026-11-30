// cpp_equity - a Monte Carlo equity bot for the Agentic Poker Arena.
//
// Strategy, in one line: simulate the hand to the river thousands of times,
// then bet in proportion to how often it wins.
//
// How it decides
// --------------
// Every decision starts with a rollout. Deal each live opponent two random
// cards from the unseen deck, run the remaining board out, score every hand
// with a 7-card evaluator, and tally the wins. Thousands of samples in a few
// milliseconds give an equity estimate good to about a percentage point, which
// is far finer than any betting decision needs.
//
// That equity is then compared against the price the engine quotes:
//
//       break_even = to_call / (pot + to_call)
//
// Call above break-even, raise well above it, fold below. Preflop uses the
// same machinery - with no board, the rollout is a full five-card runout - so
// there is no hand chart anywhere in this bot and no poker knowledge beyond
// "the best five cards win".
//
// Why raw equity is not enough
// ----------------------------
// A rollout answers "how often does this hand beat two random cards?" - but an
// opponent who has just raised is not holding random cards. Taking the rollout
// at face value produces a bot that re-raises forever: the pot grows with every
// raise, which lowers the break-even price, which makes the next re-raise look
// better still. Two such bots shove their entire stacks on hand 1 with nothing.
//
// Two corrections fix it, and both amount to respecting aggression:
//
//   * Range tightening - every bet or raise an opponent has made this hand
//     knocks a few points off the equity estimate, because each one narrows
//     their range upward. Three streets of aggression is a lot of information
//     and the rollout knows none of it.
//   * A price premium on big bets - the margin demanded over break-even grows
//     with the size of the bet being faced, relative to the pot it was bet
//     into. A quarter-pot stab is cheap and worth a look; a pot-sized river bet
//     is a claim, and calling it needs a real hand rather than a technically
//     profitable price.
//   * A rising bar to re-raise - the first raise on a street needs a moderate
//     hand, the second a much better one, the third better still. A raise war
//     terminates in a couple of rounds instead of in an all-in.
//
// Why a real JSON parser
// ----------------------
// Unlike cpp_halfpot, which scans for a handful of unique scalar keys, this bot
// needs `hole`, `board` and `seats`. The names inside those arrays repeat, so a
// key scanner would read the wrong one. The parser below is a plain recursive
// descent over the subset of JSON the engine emits.
//
// Assumptions where the brief is open
// -----------------------------------
//   * Opponents are modelled as holding two random cards. That understates a
//     tight opponent's range and overstates a maniac's, which makes this bot
//     fold a little too often against rocks. Correcting it needs opponent
//     modelling, which is a strategy choice rather than a platform one.
//   * The rollout budget is wall-clock bounded (AGENT_SPEC.md 3.1), never a
//     fixed sample count: the host ramps its CPU clock under load. It is also
//     capped well under the engine's own deadline - the default is a few
//     milliseconds, so a 200-hand match finishes while you watch. Raise it with
//     CPP_EQUITY_MS for a stronger, slower bot.
//   * Randomness comes from the engine's seed, not the clock, so matches
//     replay identically (AGENT_SPEC.md 4.5).
//
// Build: make      (or: g++ -O2 -std=c++17 -o equity bot.cpp)

#include <algorithm>
#include <array>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <cctype>
#include <iostream>
#include <map>
#include <memory>
#include <string>
#include <vector>

namespace {

constexpr int PROTOCOL_VERSION = 1;

// ------------------------------------------------------------------ JSON

struct Json;
using JsonPtr = std::shared_ptr<Json>;

struct Json {
    enum Kind { Null, Bool, Num, Str, Arr, Obj } kind = Null;
    bool boolean = false;
    double number = 0;
    std::string text;
    std::vector<JsonPtr> items;
    std::map<std::string, JsonPtr> fields;

    const Json* get(const std::string& key) const {
        if (kind != Obj) return nullptr;
        auto it = fields.find(key);
        return it == fields.end() ? nullptr : it->second.get();
    }
    long long as_int(long long fallback = 0) const {
        return kind == Num ? static_cast<long long>(number) : fallback;
    }
    std::string as_str(const std::string& fallback = "") const {
        return kind == Str ? text : fallback;
    }
};

// Reads the strict subset of JSON the engine emits: no comments, no trailing
// commas, no surrogate pairs. Anything else parses as Null rather than
// throwing, because a bot that dies on a message it did not expect is worse
// than one that falls back to a safe action.
class Parser {
public:
    explicit Parser(const std::string& s) : s_(s) {}

    JsonPtr parse() {
        skip();
        return value();
    }

private:
    const std::string& s_;
    size_t i_ = 0;

    void skip() {
        while (i_ < s_.size() && (s_[i_] == ' ' || s_[i_] == '\t' || s_[i_] == '\n' || s_[i_] == '\r')) ++i_;
    }
    bool eat(char c) {
        skip();
        if (i_ < s_.size() && s_[i_] == c) { ++i_; return true; }
        return false;
    }

    JsonPtr value() {
        skip();
        if (i_ >= s_.size()) return std::make_shared<Json>();
        switch (s_[i_]) {
            case '{': return object();
            case '[': return array();
            case '"': return string();
            case 't': i_ += 4; return boolean(true);
            case 'f': i_ += 5; return boolean(false);
            case 'n': i_ += 4; return std::make_shared<Json>();
            default:  return number();
        }
    }

    JsonPtr boolean(bool b) {
        auto j = std::make_shared<Json>();
        j->kind = Json::Bool;
        j->boolean = b;
        return j;
    }

    JsonPtr number() {
        size_t start = i_;
        while (i_ < s_.size() && (std::isdigit(static_cast<unsigned char>(s_[i_])) ||
                                  s_[i_] == '-' || s_[i_] == '+' || s_[i_] == '.' ||
                                  s_[i_] == 'e' || s_[i_] == 'E')) ++i_;
        auto j = std::make_shared<Json>();
        if (i_ == start) return j;                       // not a number at all
        j->kind = Json::Num;
        j->number = std::strtod(s_.substr(start, i_ - start).c_str(), nullptr);
        return j;
    }

    JsonPtr string() {
        auto j = std::make_shared<Json>();
        j->kind = Json::Str;
        if (!eat('"')) return j;
        while (i_ < s_.size() && s_[i_] != '"') {
            if (s_[i_] == '\\' && i_ + 1 < s_.size()) {
                ++i_;
                switch (s_[i_]) {
                    case 'n': j->text.push_back('\n'); break;
                    case 't': j->text.push_back('\t'); break;
                    case 'u': i_ += 4; break;            // engine emits none
                    default:  j->text.push_back(s_[i_]);
                }
                ++i_;
            } else {
                j->text.push_back(s_[i_++]);
            }
        }
        ++i_;                                            // closing quote
        return j;
    }

    JsonPtr array() {
        auto j = std::make_shared<Json>();
        j->kind = Json::Arr;
        eat('[');
        if (eat(']')) return j;
        do { j->items.push_back(value()); } while (eat(','));
        eat(']');
        return j;
    }

    JsonPtr object() {
        auto j = std::make_shared<Json>();
        j->kind = Json::Obj;
        eat('{');
        if (eat('}')) return j;
        do {
            JsonPtr key = string();
            eat(':');
            j->fields[key->text] = value();
        } while (eat(','));
        eat('}');
        return j;
    }
};

// ------------------------------------------------------------ evaluator

// A card is 0..51 as rank * 4 + suit, so rank is card / 4 and suit is card % 4.
constexpr const char* RANKS = "23456789TJQKA";
constexpr const char* SUITS = "shdc";

int parse_card(const std::string& c) {
    if (c.size() < 2) return -1;
    const char* r = std::strchr(RANKS, c[0]);
    const char* s = std::strchr(SUITS, c[1]);
    if (!r || !s) return -1;
    return static_cast<int>((r - RANKS) * 4 + (s - SUITS));
}

// Highest rank index completing a 5-card run in `mask`, or -1. The wheel
// A-2-3-4-5 returns 3, since the ace plays low there.
int straight_high(uint32_t mask) {
    for (int high = 12; high >= 4; --high) {
        const uint32_t need = 0b11111u << (high - 4);
        if ((mask & need) == need) return high;
    }
    constexpr uint32_t WHEEL = (1u << 12) | 0b1111u;
    return (mask & WHEEL) == WHEEL ? 3 : -1;
}

// Pack a comparable strength: category in the high bits, then the category's
// tiebreakers in significance order. Plain integer comparison ranks two hands.
uint32_t pack(uint32_t category, std::initializer_list<int> tiebreakers) {
    uint32_t v = category << 20;
    int shift = 16;
    for (int t : tiebreakers) {
        v |= static_cast<uint32_t>(t) << shift;
        shift -= 4;
    }
    return v;
}

uint32_t eval7(const int* cards, int n) {
    int rank_count[13] = {0};
    uint32_t suit_mask[4] = {0};
    int suit_count[4] = {0};
    uint32_t mask = 0;

    for (int i = 0; i < n; ++i) {
        const int r = cards[i] / 4, s = cards[i] % 4;
        ++rank_count[r];
        ++suit_count[s];
        suit_mask[s] |= 1u << r;
        mask |= 1u << r;
    }

    for (int s = 0; s < 4; ++s) {
        if (suit_count[s] < 5) continue;
        const int sf = straight_high(suit_mask[s]);
        if (sf >= 0) return pack(8, {sf});
        int top[5], k = 0;
        for (int r = 12; r >= 0 && k < 5; --r)
            if (suit_mask[s] & (1u << r)) top[k++] = r;
        return pack(5, {top[0], top[1], top[2], top[3], top[4]});
    }

    // Rank multiplicities, most numerous first and highest rank first within a
    // count, which is the order every category's tiebreakers want.
    // Fixed storage, no allocation: eval7 is the inner loop of every rollout.
    std::array<std::pair<int, int>, 13> groups{};   // (count, rank)
    int n_groups = 0;
    for (int r = 12; r >= 0; --r)
        if (rank_count[r]) groups[n_groups++] = {rank_count[r], r};
    std::sort(groups.begin(), groups.begin() + n_groups, std::greater<>());

    // Highest `want` ranks not already used by the category itself. With seven
    // cards the leftovers can include a third pair, so this cannot just read
    // the next group - it has to pick by rank.
    auto kickers = [&](int skip_a, int skip_b, int want) {
        std::array<int, 5> out{};
        int k = 0;
        for (int r = 12; r >= 0 && k < want; --r) {
            if (!rank_count[r] || r == skip_a || r == skip_b) continue;
            out[k++] = r;
        }
        return out;
    };

    const int n_top = groups[0].first;
    const int top_rank = groups[0].second;
    const int second = n_groups > 1 ? groups[1].first : 0;
    const int second_rank = n_groups > 1 ? groups[1].second : 0;

    if (n_top == 4) return pack(7, {top_rank, kickers(top_rank, -1, 1)[0]});
    if (n_top == 3 && second >= 2) return pack(6, {top_rank, second_rank});

    const int st = straight_high(mask);
    if (st >= 0) return pack(4, {st});

    if (n_top == 3) {
        const auto k = kickers(top_rank, -1, 2);
        return pack(3, {top_rank, k[0], k[1]});
    }
    if (n_top == 2 && second == 2) {
        const auto k = kickers(top_rank, second_rank, 1);
        return pack(2, {top_rank, second_rank, k[0]});
    }
    if (n_top == 2) {
        const auto k = kickers(top_rank, -1, 3);
        return pack(1, {top_rank, k[0], k[1], k[2]});
    }
    const auto k = kickers(-1, -1, 5);
    return pack(0, {k[0], k[1], k[2], k[3], k[4]});
}

// -------------------------------------------------------------- rollouts

// xoshiro-style 64-bit PRNG. Seeded from the engine, never from the clock.
struct Rng {
    uint64_t s;
    explicit Rng(uint64_t seed) : s(seed ? seed : 0x9E3779B97F4A7C15ull) {}
    uint64_t next() {
        s ^= s << 13; s ^= s >> 7; s ^= s << 17;
        return s;
    }
    // Lemire's bounded reduction: one multiply, no modulo bias worth caring about.
    int below(int n) { return static_cast<int>((next() >> 32) * static_cast<uint64_t>(n) >> 32); }
};

double equity(const std::vector<int>& hole, const std::vector<int>& board,
              int opponents, Rng& rng, double budget_ms) {
    bool seen[52] = {false};
    for (int c : hole) seen[c] = true;
    for (int c : board) seen[c] = true;

    std::vector<int> deck;
    deck.reserve(52);
    for (int c = 0; c < 52; ++c) if (!seen[c]) deck.push_back(c);

    const int need_board = 5 - static_cast<int>(board.size());
    const int draws = need_board + 2 * opponents;
    if (draws > static_cast<int>(deck.size())) return 0.5;    // cannot happen at 6 seats

    const auto start = std::chrono::steady_clock::now();
    const auto budget = std::chrono::microseconds(static_cast<long long>(budget_ms * 1000));

    double wins = 0;
    long long trials = 0;
    std::array<int, 7> mine{}, theirs{};
    for (int i = 0; i < static_cast<int>(hole.size()); ++i) mine[i] = hole[i];

    for (;;) {
        // The clock is checked once per block: steady_clock() is cheap but at
        // these budgets it would otherwise be a measurable share of the work.
        for (int block = 0; block < 256; ++block) {
            // Partial Fisher-Yates over the live deck: drawing without
            // replacement without rebuilding the deck each sample.
            for (int d = 0; d < draws; ++d) std::swap(deck[d], deck[d + rng.below(static_cast<int>(deck.size()) - d)]);

            int n = static_cast<int>(hole.size());
            for (int c : board) mine[n++] = c;
            for (int d = 0; d < need_board; ++d) mine[n++] = deck[d];
            const uint32_t my_rank = eval7(mine.data(), n);

            uint32_t best = 0;
            int ties = 0;
            for (int o = 0; o < opponents; ++o) {
                theirs[0] = deck[need_board + 2 * o];
                theirs[1] = deck[need_board + 2 * o + 1];
                for (int i = 2; i < n; ++i) theirs[i] = mine[i];
                const uint32_t r = eval7(theirs.data(), n);
                if (r > best) { best = r; ties = 1; }
                else if (r == best) ++ties;
            }

            if (my_rank > best) wins += 1.0;
            else if (my_rank == best) wins += 1.0 / (ties + 1);
            ++trials;
        }
        if (std::chrono::steady_clock::now() - start >= budget) break;
    }
    return wins / static_cast<double>(trials);
}

// ------------------------------------------------------------------- bot

double env_ms(const char* name, double fallback) {
    const char* v = std::getenv(name);
    if (!v) return fallback;
    const double d = std::strtod(v, nullptr);
    return d > 0 ? d : fallback;
}

void send(const std::string& body) {
    std::cout << "{\"v\":" << PROTOCOL_VERSION << "," << body << "}\n" << std::flush;
}

std::vector<int> card_array(const Json* j) {
    std::vector<int> out;
    if (!j || j->kind != Json::Arr) return out;
    for (const auto& item : j->items) {
        const int c = parse_card(item->as_str());
        if (c >= 0) out.push_back(c);
    }
    return out;
}

class Bot {
public:
    void entry(const Json& m) {
        rng_ = Rng(static_cast<uint64_t>(m.get("rng_seed") ? m.get("rng_seed")->as_int() : 1));
        me_ = static_cast<int>(m.get("me") ? m.get("me")->as_int() : 0);
        budget_ms_ = env_ms("CPP_EQUITY_MS", 8.0);
        std::cerr << "cpp_equity: seat " << me_
                  << ", stack " << (m.get("starting_stack") ? m.get("starting_stack")->as_int() : 0)
                  << ", rollout budget " << budget_ms_ << "ms\n";
    }

    std::string decide(const Json& m) {
        const auto hole = card_array(m.get("hole"));
        const auto board = card_array(m.get("board"));
        const long long pot = m.get("pot")->as_int();
        const long long to_call = m.get("to_call")->as_int();
        const long long current_bet = m.get("current_bet")->as_int();
        const long long min_raise = m.get("min_raise_to")->as_int();
        const long long max_raise = m.get("max_raise_to")->as_int();

        // Voluntary aggression from `hand_log`. Blinds are posted by the
        // engine and never appear as actions, so nothing here mistakes a forced
        // bet for a raise. The two counters are scoped differently on purpose:
        // escalation control is a per-street question, because a re-raise war
        // happens inside one betting round, while range tightening is a
        // per-hand one - a player who raised preflop and bet the flop has told
        // you about their hand twice.
        int my_street_raises = 0, their_hand_raises = 0;
        const std::string street = m.get("street")->as_str();
        if (const Json* log = m.get("hand_log")) {
            for (const auto& a : log->items) {
                const std::string act = a->get("action") ? a->get("action")->as_str() : "";
                if (act != "bet" && act != "raise" && act != "allin") continue;
                const bool is_me = a->get("seat") && a->get("seat")->as_int() == me_;
                if (!is_me) { ++their_hand_raises; continue; }
                if (a->get("street") && a->get("street")->as_str() == street) ++my_street_raises;
            }
        }

        int opponents = 0;
        if (const Json* seats = m.get("seats")) {
            for (const auto& s : seats->items) {
                const int seat = static_cast<int>(s->get("seat")->as_int());
                const std::string st = s->get("status")->as_str();
                if (seat != me_ && (st == "active" || st == "allin")) ++opponents;
            }
        }
        if (opponents < 1) opponents = 1;

        const double raw = equity(hole, board, opponents, rng_, budget_ms_);
        const double eq = raw - 0.05 * std::min(their_hand_raises, 4);
        const double break_even = to_call > 0
            ? static_cast<double>(to_call) / static_cast<double>(pot + to_call)
            : 0.0;

        // Their bet, measured against the pot it was bet into.
        const double bet_fraction = to_call > 0
            ? static_cast<double>(to_call) / static_cast<double>(std::max<long long>(pot - to_call, 1))
            : 0.0;
        const double call_margin = 0.03 + 0.18 * std::min(bet_fraction, 1.5);

        // The bar for putting more money in rises with every raise already
        // made - this is what stops a raise war.
        const double escalation = 0.10 * my_street_raises;

        if (to_call == 0) {
            // Free card. Bet when ahead of a random hand by enough that a call
            // from a worse hand is the likely reply.
            if (eq > 0.52 + escalation && min_raise > 0) return wager(eq, pot, current_bet, min_raise, max_raise);
            return "\"action\":\"check\"";
        }
        const double raise_bar = std::max(break_even + 0.18, 0.58 + escalation);
        if (eq > raise_bar && min_raise > 0) return wager(eq, pot, current_bet, min_raise, max_raise);
        if (eq >= break_even + call_margin) return "\"action\":\"call\"";
        return "\"action\":\"fold\"";
    }

private:
    // Size by equity, then clamp into the legal window. `bet` and `raise` are
    // not interchangeable: betting into a live bet is a Tier 2 violation
    // (AGENT_SPEC.md 5.2), so the verb follows `current_bet`.
    std::string wager(double eq, long long pot, long long current_bet,
                      long long min_raise, long long max_raise) const {
        const double fraction = eq < 0.70 ? 0.5 : (eq < 0.86 ? 0.8 : 1.25);
        long long target = current_bet + static_cast<long long>(fraction * static_cast<double>(pot));
        target = std::max(min_raise, std::min(target, max_raise));
        const char* verb = current_bet == 0 ? "bet" : "raise";
        return std::string("\"action\":\"") + verb + "\",\"amount\":" + std::to_string(target);
    }

    Rng rng_{1};
    int me_ = 0;
    double budget_ms_ = 8.0;
};

}  // namespace

int main() {
    std::ios::sync_with_stdio(false);
    Bot bot;
    std::string line;

    while (std::getline(std::cin, line)) {
        if (line.empty()) continue;
        JsonPtr msg = Parser(line).parse();
        if (!msg || msg->kind != Json::Obj) continue;

        const std::string type = msg->get("type") ? msg->get("type")->as_str() : "";
        const long long id = msg->get("id") ? msg->get("id")->as_int() : 0;

        if (type == "entry") {
            bot.entry(*msg);
            send("\"type\":\"ready\",\"id\":" + std::to_string(id) +
                 ",\"name\":\"cpp_equity\",\"author\":\"house\",\"language\":\"cpp\"");
        } else if (type == "action_request") {
            send("\"type\":\"action\",\"id\":" + std::to_string(id) + "," + bot.decide(*msg));
        } else if (type == "shutdown") {
            std::cerr << "cpp_equity: shutting down\n";
            break;
        }
        // hand_start and hand_end expect NO reply. Unknown types are ignored.
    }
    return 0;
}
