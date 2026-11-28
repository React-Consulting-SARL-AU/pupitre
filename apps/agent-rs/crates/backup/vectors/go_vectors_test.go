package archive

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"encoding/base64"
	"encoding/json"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"time"

	"pupitre.studio/agent/internal/backup/seal"
)

const vectorRecipient = "A10gydBSR5g4m/L8q8Msuz7sSJNSPyytp4QgelrXxEw="
const vectorPrivate = "3/kJOuP+i9Ij0TrB+P4qgR/v3lb1+P8Tc5eNFVeKsEk="

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func at(nanos int64) time.Time { return time.Unix(0, nanos) }

func buildVectorTree(t *testing.T, root string, inTreeLinks bool) {
	long := "deep/" + strings.Repeat("a", 60) + "/" + strings.Repeat("b", 60) + "/file.txt"
	data := make([]byte, 1500)
	for i := range data {
		data[i] = byte(i % 251)
	}

	files := []struct {
		rel     string
		content []byte
		mode    os.FileMode
		mtime   int64
	}{
		{"src/main.go", []byte("package main\n"), 0o640, 1700000000_400000000},
		{"src/café.txt", []byte("accents\n"), 0o644, 1700000000_500000000},
		{long, []byte("deep\n"), 0o600, 1700000002_000000000},
		{"long-" + strings.Repeat("c", 110), []byte("long\n"), 0o644, 1700000003_000000000},
		{"bin/tool", []byte("#!/bin/sh\n"), 0o755 | os.ModeSetuid, 1700000004_000000000},
		{"node_modules/x/index.js", []byte("skipped"), 0o644, 1700000005_000000000},
		{"data.bin", data, 0o644, 1700000006_000000000},
	}

	must(t, os.MkdirAll(root, 0o755))
	for _, f := range files {
		full := filepath.Join(root, f.rel)
		must(t, os.MkdirAll(filepath.Dir(full), 0o755))
		must(t, os.WriteFile(full, f.content, 0o600))
		must(t, os.Chmod(full, f.mode))
	}

	links := map[string]string{"outside": "/etc/passwd"}
	if inTreeLinks {
		links["inside"] = "src/main.go"
		links["longlink"] = "src/" + strings.Repeat("x/../", 25) + "main.go"
	}
	for name, target := range links {
		must(t, os.Symlink(target, filepath.Join(root, name)))
		must(t, exec.Command("touch", "-h", "-d", "2023-11-14T22:13:30Z", filepath.Join(root, name)).Run())
	}

	must(t, syscall.Mkfifo(filepath.Join(root, "pipe"), 0o644))

	for _, f := range files {
		must(t, os.Chtimes(filepath.Join(root, f.rel), at(f.mtime), at(f.mtime)))
	}

	dirs := []string{"deep/" + strings.Repeat("a", 60) + "/" + strings.Repeat("b", 60), "deep/" + strings.Repeat("a", 60), "deep", "bin", "node_modules/x", "node_modules", "src", "."}
	must(t, os.Chmod(filepath.Join(root, "deep", strings.Repeat("a", 60)), 0o700))
	for _, dir := range dirs {
		must(t, os.Chtimes(filepath.Join(root, dir), at(1700000020_250000000), at(1700000020_250000000)))
	}
}

func TestZZWriteVectors(t *testing.T) {
	out := os.Getenv("PUPITRE_VECTORS")
	if out == "" {
		t.Skip("no PUPITRE_VECTORS")
	}

	root := filepath.Join(t.TempDir(), "tree")
	buildVectorTree(t, root, false)

	var headers []string
	for _, header := range []*tar.Header{
		{Name: "link", Typeflag: tar.TypeSymlink, Mode: 0o777, ModTime: time.Unix(1700000000, 0), Linkname: "src/" + strings.Repeat("x/../", 25) + "main.go"},
		{Name: "café", Typeflag: tar.TypeSymlink, Mode: 0o777, ModTime: time.Unix(1700000000, 0), Linkname: "déjà"},
		{Name: "huge.bin", Typeflag: tar.TypeReg, Mode: 0o644, Size: 9 << 30, ModTime: time.Unix(1700000000, 0)},
		{Name: "old.txt", Typeflag: tar.TypeReg, Mode: 0o644, ModTime: time.Unix(-86400, 0)},
		{Name: strings.Repeat("d", 120) + "/" + strings.Repeat("e", 40) + "/", Typeflag: tar.TypeDir, Mode: 0o755, ModTime: time.Unix(1700000000, 0)},
		{Name: strings.Repeat("f", 30) + "/" + strings.Repeat("g", 130), Typeflag: tar.TypeReg, Mode: 0o600, ModTime: time.Unix(1700000000, 0)},
	} {
		var one bytes.Buffer
		must(t, tar.NewWriter(&one).WriteHeader(header))
		headers = append(headers, base64.StdEncoding.EncodeToString(one.Bytes()))
	}

	source := Source{Root: root, Entries: []string{Whole}, Skip: ExcludingDirs([]string{"node_modules"})}

	var tree bytes.Buffer
	must(t, Write(&tree, source))

	fingerprint, err := Fingerprint(source, "project:full")
	must(t, err)

	var files bytes.Buffer
	must(t, WriteFiles(&files, []File{
		{Name: "etc/pupitre/install.json", Content: []byte("{}\n"), Mode: 0o600, ModTime: time.Unix(1700000000, 600000000)},
		{Name: "var/lib/pupitre/projects.running.json", Content: []byte(`["intranet"]`), Mode: 0o644, ModTime: time.Unix(1700000001, 0)},
	}))

	recipient, err := seal.DecodeKey(vectorRecipient)
	must(t, err)

	var part bytes.Buffer
	sealer, err := seal.NewWriter(&part, recipient, seal.Options{ChunkBytes: 4096})
	must(t, err)
	zipped := gzip.NewWriter(sealer)
	_, err = zipped.Write(tree.Bytes())
	must(t, err)
	must(t, zipped.Close())
	must(t, sealer.Close())

	encoded, err := json.MarshalIndent(map[string]any{
		"tree":        base64.StdEncoding.EncodeToString(tree.Bytes()),
		"fingerprint": fingerprint,
		"files":       base64.StdEncoding.EncodeToString(files.Bytes()),
		"headers":     headers,
		"part":        base64.StdEncoding.EncodeToString(part.Bytes()),
		"private_key": vectorPrivate,
	}, "", "  ")
	must(t, err)
	must(t, os.WriteFile(out, append(encoded, '\n'), 0o644))
}

func TestZZReadRustPart(t *testing.T) {
	in := os.Getenv("PUPITRE_RUST_PART")
	if in == "" {
		t.Skip("no PUPITRE_RUST_PART")
	}

	raw, err := os.ReadFile(in)
	must(t, err)

	private, err := seal.DecodeKey(vectorPrivate)
	must(t, err)

	opened, err := seal.NewReader(bytes.NewReader(raw), private)
	must(t, err)
	unzipped, err := gzip.NewReader(opened)
	must(t, err)
	tarred, err := io.ReadAll(unzipped)
	must(t, err)

	target := t.TempDir()
	must(t, Extract(bytes.NewReader(tarred), target, Unchanged))

	root := filepath.Join(t.TempDir(), "tree")
	buildVectorTree(t, root, true)
	for _, rel := range []string{"src/main.go", "src/café.txt", "deep/" + strings.Repeat("a", 60) + "/" + strings.Repeat("b", 60) + "/file.txt", "long-" + strings.Repeat("c", 110), "bin/tool", "data.bin"} {
		want, err := os.ReadFile(filepath.Join(root, rel))
		must(t, err)
		got, err := os.ReadFile(filepath.Join(target, rel))
		must(t, err)
		if !bytes.Equal(got, want) {
			t.Fatalf("%s differs", rel)
		}
		wantInfo, _ := os.Stat(filepath.Join(root, rel))
		gotInfo, _ := os.Stat(filepath.Join(target, rel))
		if gotInfo.Mode().Perm() != wantInfo.Mode().Perm() || !gotInfo.ModTime().Equal(wantInfo.ModTime().Round(time.Second)) {
			t.Fatalf("%s: mode %v vs %v, time %v vs %v", rel, gotInfo.Mode(), wantInfo.Mode(), gotInfo.ModTime(), wantInfo.ModTime())
		}
	}

	for name, target2 := range map[string]string{"inside": "src/main.go", "longlink": "src/" + strings.Repeat("x/../", 25) + "main.go"} {
		got, err := os.Readlink(filepath.Join(target, name))
		must(t, err)
		if got != target2 {
			t.Fatalf("%s -> %s", name, got)
		}
	}

	for _, gone := range []string{"outside", "pipe", "node_modules"} {
		if _, err := os.Lstat(filepath.Join(target, gone)); err == nil {
			t.Fatalf("%s came back", gone)
		}
	}

	t.Logf("a Rust part of %d bytes opened, unzipped and extracted with Go", len(raw))
}
