package main

import (
	"encoding/json"
	"log"
	"net/http"
	"os"
	"time"
)

// Order is one line of the shop's ledger.
type Order struct {
	ID       int       `json:"id"`
	Total    float64   `json:"total"`
	Paid     bool      `json:"paid"`
	PlacedAt time.Time `json:"placedAt"`
}

const defaultLimit = 20

func orders(w http.ResponseWriter, r *http.Request) {
	list := []Order{{ID: 1042, Total: 89.5, Paid: true, PlacedAt: time.Now()}}

	w.Header().Set("Content-Type", "application/json")
	if err := json.NewEncoder(w).Encode(list[:min(len(list), defaultLimit)]); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
	}
}

func main() {
	addr := os.Getenv("LISTEN")
	if addr == "" {
		addr = "127.0.0.1:8081"
	}

	http.HandleFunc("/orders", orders)
	log.Printf("listening on %s", addr)
	log.Fatal(http.ListenAndServe(addr, nil))
}
