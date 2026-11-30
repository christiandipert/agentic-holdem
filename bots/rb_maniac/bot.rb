#!/usr/bin/env ruby
# frozen_string_literal: true

# rb_maniac - the maniac of the Agentic Poker Arena.
#
# Strategy, in one line: raise. Raise again. Fold only when the alternative is
# handing over the whole stack with nothing.
#
# Why a bot this reckless exists
# ------------------------------
# A maniac is the other end of the yardstick from java_nit, and it earns its
# seat three ways.
#
#   * It is the bot that punishes timidity. Any bot that folds too much loses
#     to this one, which is a much sharper test than losing to good play - if
#     your bot cannot beat rb_maniac, it is folding too often, full stop.
#   * It is the bot that exposes a bot that cannot be exploited back. Playing
#     this recklessly is genuinely bad, and a strong opponent should beat it
#     convincingly. A bot that merely breaks even against it is leaving money
#     on the table.
#   * It is the engine's stress test. Constant raising drives the parts of the
#     rules that quieter bots never touch: all-ins, short all-ins below the
#     minimum raise, side pots, and the raise-cap edges. A match against this
#     bot is the fastest way to find out whether the arena's chip conservation
#     holds up under pressure.
#
# How it decides
# --------------
# There is barely a decision to make, which is the point - this is the shortest
# of the house bots by a wide margin.
#
#   * Nothing owed: bet, almost always, for a big fraction of the pot.
#   * Facing a bet: raise if the hand is anything at all, call if it is not.
#   * Fold only when the bet would take most of the stack AND the hand is
#     genuinely empty - no pair, no draw, nothing.
#
# The "almost always" is a seeded coin flip. Even a maniac that raises 100% of
# the time is readable: you simply stop believing its bets. Checking back a
# small share of the time means its checks carry information too, which is the
# one piece of craft in this file.
#
# Assumptions where the brief is open
# -----------------------------------
#   * "Any pair" counts board pairs the bot does not share, which badly
#     overrates its hand on a paired board. Left in deliberately: a maniac that
#     correctly reads a paired board is not a maniac.
#   * Randomness comes from the engine's seed, not the clock, so a match
#     replays identically (AGENT_SPEC.md 4.5).
#
# Run: ruby bot.rb      (nothing to build)

require 'json'

PROTOCOL_VERSION = 1
RANKS = '23456789TJQKA'

def send(msg)
  # One JSON object per line, flushed. A buffered line looks exactly like a bot
  # that never answered.
  $stdout.puts(JSON.generate(msg))
  $stdout.flush
end

def log(text)
  warn "rb_maniac: #{text}"
end

def rank_of(card)
  RANKS.index(card[0])
end

# Does this hand have anything at all? A pair, two to a flush draw's worth of
# suitedness, or two cards to a straight. Used only to decide whether even a
# maniac should give up.
def something?(hole, board)
  all = hole + board
  ranks = all.map { |c| rank_of(c) }
  return true if ranks.tally.values.any? { |n| n >= 2 }

  suits = all.map { |c| c[1] }.tally.values.max || 0
  return true if suits >= 4 && board.length < 5

  # Four to a straight: any four ranks inside a five-card window.
  window = ranks.uniq.sort
  window.each_with_index do |low, i|
    inside = window[i..].count { |r| r - low <= 4 }
    return true if inside >= 4 && board.length < 5
  end
  false
end

class Maniac
  def initialize
    @rng = Random.new(0)
    @me = 0
  end

  def entry(msg)
    @rng = Random.new(msg['rng_seed'].to_i)
    @me = msg['me']
    log "seat #{@me}, stack #{msg['starting_stack']}, bb #{msg['big_blind']}"
  end

  def decide(msg)
    to_call = msg['to_call']
    pot = msg['pot']
    min_raise = msg['min_raise_to']
    max_raise = msg['max_raise_to']
    stack = msg['seats'].find { |s| s['seat'] == @me }['stack']

    my_raises = msg['hand_log'].count do |a|
      a['seat'] == @me && a['street'] == msg['street'] &&
        %w[bet raise allin].include?(a['action'])
    end

    # Even a maniac stops re-raising eventually, or two of them would play every
    # hand for stacks. Three raises on one street is the limit.
    willing = my_raises < 3 && @rng.rand < 0.85

    if to_call.zero?
      return wager(msg, pot, min_raise, max_raise) if willing && min_raise.positive?

      return ['check', nil]
    end

    # Facing a bet that would take most of the stack with nothing to show for
    # it is the one spot where folding beats raising.
    all_in_price = to_call >= 0.7 * stack
    return ['fold', nil] if all_in_price && !something?(msg['hole'], msg['board'])

    return wager(msg, pot, min_raise, max_raise) if willing && min_raise.positive?

    ['call', nil]
  end

  # Three quarters of the pot, or the whole pot a quarter of the time, clamped
  # into the legal window. `bet` and `raise` are not interchangeable: betting
  # into a live bet is a Tier 2 violation (AGENT_SPEC.md 5.2).
  def wager(msg, pot, min_raise, max_raise)
    fraction = @rng.rand < 0.25 ? 1.0 : 0.75
    target = msg['current_bet'] + (fraction * pot).round
    target = target.clamp(min_raise, max_raise)
    verb = msg['current_bet'].zero? ? 'bet' : 'raise'
    [verb, target]
  end
end

bot = Maniac.new

$stdin.each_line do |line|
  line = line.strip
  next if line.empty?

  begin
    msg = JSON.parse(line)
  rescue JSON::ParserError => e
    # Never crash on a line we cannot read; the engine is the authority.
    log "unreadable line: #{e.message}"
    next
  end

  case msg['type']
  when 'entry'
    bot.entry(msg)
    send({ 'v' => PROTOCOL_VERSION, 'type' => 'ready', 'id' => msg['id'],
           'name' => 'rb_maniac', 'author' => 'house', 'language' => 'ruby' })
  when 'action_request'
    action, amount = bot.decide(msg)
    reply = { 'v' => PROTOCOL_VERSION, 'type' => 'action', 'id' => msg['id'], 'action' => action }
    reply['amount'] = amount unless amount.nil?
    send(reply)
  when 'shutdown'
    log 'shutting down'
    break
  end
  # hand_start and hand_end expect NO reply. Unknown types are ignored, which is
  # what keeps this bot working when the engine adds messages.
end
