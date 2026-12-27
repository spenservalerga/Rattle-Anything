package original

import (
	"encoding/json"
	"os"
	"testing"
)

// Measure the standard library code exercised by exactly the recorded calls.
func TestCorpus(t *testing.T) {
	for _, unit := range []string{"is_abs", "split", "ext", "base", "clean", "dir", "join", "match_path"} {
		suffix := "-" + unit
		if unit == "is_abs" {
			suffix = ""
		}
		f, err := os.Open("../port/.rattle-anything/cases" + suffix + ".jsonl")
		if err != nil {
			t.Fatal(err)
		}
		dec := json.NewDecoder(f)
		for dec.More() {
			var row struct{ Args []json.RawMessage }
			if err := dec.Decode(&row); err != nil {
				t.Fatal(err)
			}
			if unit == "join" {
				var parts [][]byte
				if err := json.Unmarshal(row.Args[0], &parts); err != nil {
					t.Fatal(err)
				}
				Join(parts)
				continue
			}
			var p []byte
			if err := json.Unmarshal(row.Args[0], &p); err != nil {
				t.Fatal(err)
			}
			switch unit {
			case "match_path":
				var name []byte
				if err := json.Unmarshal(row.Args[1], &name); err != nil {
					t.Fatal(err)
				}
				MatchPath(p, name)
			case "is_abs":
				IsAbs(p)
			case "split":
				Split(p)
			case "ext":
				Ext(p)
			case "base":
				Base(p)
			case "clean":
				Clean(p)
			case "dir":
				Dir(p)
			}
		}
		f.Close()
	}
}
