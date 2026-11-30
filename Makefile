# agentic-holdem
#
# The one-command entry point:  make        builds the engine and every bot
#                               make play   plays a match
#                               make help   lists everything
#
# Bots are discovered, not listed: any directory under bots/ with a Makefile is
# compiled by `make bots`, and any directory with a bot.json is registered with
# the arena. Interpreted bots (Python, Node, Ruby) have no Makefile and need no
# build step, so they are simply skipped here.

CARGO ?= cargo
HOLDEM := ./target/release/holdem

BOT_MAKEFILES := $(wildcard bots/*/Makefile)
BOT_DIRS      := $(patsubst %/Makefile,%,$(BOT_MAKEFILES))

.PHONY: all help engine bots test check-bots play tournament list gui watch shot preflop-table clean clean-runs $(BOT_DIRS)

all: engine bots

help:
	@echo 'agentic-holdem'
	@echo
	@echo '  make              build the engine and every compiled bot'
	@echo '  make engine       build the arena binary only'
	@echo '  make bots         build the compiled bots only'
	@echo '  make test         run the engine test suite'
	@echo '  make check-bots   check every bot against the protocol'
	@echo '  make play         play one match (prompts for the starting stack)'
	@echo '  make tournament   every bot against every other bot, both seats'
	@echo '  make list         list the registered bots'
	@echo '  make gui          build the live viewer (finds a new enough toolchain)'
	@echo '  make watch        build the viewer and watch the six house bots play'
	@echo '  make shot         no display? render the six-bot table to table.png'
	@echo '  make preflop-table regenerate bots/shared/preflop_equity.csv'
	@echo '  make clean        remove build output'
	@echo '  make clean-runs   remove captured match output under runs/'
	@echo
	@echo 'Compiled bots found: $(notdir $(BOT_DIRS))'
	@echo 'For the full option list:  $(HOLDEM) --help'

engine:
	$(CARGO) build --release

# Each compiled bot is its own target, so `make bots` only rebuilds what changed
# and `make bots/java_nit` builds exactly one.
bots: $(BOT_DIRS)

$(BOT_DIRS):
	$(MAKE) -C $@

test:
	$(CARGO) test

# Every registered bot, through the protocol harness. Non-zero if any fails,
# so this works as a build gate.
check-bots: all
	@fail=0; \
	for b in $$($(HOLDEM) --list-bots --names); do \
	    $(HOLDEM) conformance --bot $$b >/dev/null 2>&1 \
	        && echo "  ok   $$b" \
	        || { echo "  FAIL $$b"; $(HOLDEM) conformance --bot $$b | sed -n 's/^  \[FAIL\]/      /p'; fail=1; }; \
	done; \
	exit $$fail

play: all
	$(HOLDEM)

tournament: all
	$(HOLDEM) tournament

list: engine
	$(HOLDEM) --list-bots

# The viewer lives in its own workspace and needs a far newer compiler than the
# engine. The script finds a suitable toolchain and sets both cargo and RUSTC,
# which is the part that is easy to get wrong by hand.
gui:
	./scripts/build-gui.sh

GUI := crates/holdem-gui/target/release/holdem-gui

# Six seats is the engine's maximum, so this is the whole house line-up at once.
watch: bots gui
	$(GUI) --chips 20000 $(SIX_BOTS)

SIX_BOTS := --bot cpp_equity --bot py_tight --bot js_lag \
            --bot java_nit --bot go_pushfold --bot rb_maniac

# For an SSH session with no X forwarding: run the viewer on a virtual display
# and photograph it. Not interactive, but it answers "does it work" and "what
# does it look like" without a window.
shot: bots gui
	./scripts/screenshot-gui.sh --out table.png -- --chips 20000 $(SIX_BOTS)

# Regenerated rather than hand-maintained. The seed is pinned so that re-running
# this produces the same file and a diff means a real change, not sampling noise.
preflop-table: engine
	$(HOLDEM) preflop-table --csv --samples 200000 --seed 20261103 > bots/shared/preflop_equity.csv
	@echo "wrote bots/shared/preflop_equity.csv"

clean:
	$(CARGO) clean
	@for d in $(BOT_DIRS); do $(MAKE) -C $$d clean; done

clean-runs:
	rm -rf runs
