CXX      ?= g++
CXXFLAGS ?= -O2 -std=c++17 -Wall -Wextra

equity: bot.cpp
	$(CXX) $(CXXFLAGS) -o $@ $<

clean:
	rm -f equity

.PHONY: clean
