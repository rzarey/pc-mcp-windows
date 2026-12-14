# Fase 0 — Persiapan Lingkungan Windows 11, Antigravity IDE & Branch Orkestrasi

> **Eksekutor:** Orkestrator Utama (sesi ini, setelah konfirmasi User untuk mulai Fase 0).  
> **Spec Induk:** [WINDOWS_PORT_PLAN.md](../../WINDOWS_PORT_PLAN.md)

**Goal:** Menyiapkan toolchain **Opsi A (`x86_64-pc-windows-msvc`)** pada host Windows 11, memastikan skill `rust-anything` dan skrip orkestrasi siap dipakai di Antigravity IDE, lalu membuat branch kerja `feat/windows-native-port` beserta Orca Run aktif sebelum meluncurkan Wave 1 paralel.

**Architecture:** Menggunakan [`scripts/setup-windows-env.ps1`](../../scripts/setup-windows-env.ps1) untuk mengaudit dan menginstal `Rustlang.Rustup` (`>= 1.85`) dan `Microsoft.VisualStudio.2022.BuildTools` (`VCTools`), lalu menginisialisasi branch Git + Orca orchestration Run.

**Tech Stack:** PowerShell 5.1, `winget`, `rustup` (`x86_64-pc-windows-msvc`), Visual Studio 2022 Build Tools C++, Git for Windows, `orca.exe`.

## Global Constraints
- Jangan memodifikasi file `.rs` atau `Cargo.toml` pada Fase 0.
- Pastikan host target default Rust adalah `x86_64-pc-windows-msvc` (bukan GNU).
- Semua perintah PowerShell wajib kompatibel dengan Windows PowerShell 5.1 (pakai `;` dan cek `$LASTEXITCODE`).

## Review Focus
- `python.exe` dan `python3.exe` di `%LOCALAPPDATA%\Microsoft\WindowsApps` saat ini hanyalah stub Microsoft Store; instalasi opsional `Python.Python.3.12` harus benar-benar berada di depan `WindowsApps` atau terdeteksi sebagai biner nyata.
- Installer Visual Studio Build Tools bersifat asinkron/memerlukan waktu beberapa menit dan mungkin meminta restart shell PATH agar `vswhere.exe` / `link.exe` terbaca.
- Catatan status `rust-anything`: file skill **sudah terpasang** di Antigravity IDE (`~/.agents/skills/rust-anything/` & `~/.gemini/config/skills/rust-anything/`). Percobaan `npm install -g rust-anything` (tarball lintas-OS ~253 MB) gagal karena `EIDLETIMEOUT`; jika membutuhkan CLI `rust-anything` di Wave 4 (`app capture`), gunakan biner tunggal Windows `rust-anything-v6.0.0-x86_64-pc-windows-msvc.zip` dari GitHub Releases (atau `scoop install erkamyaman/rust-anything`) tanpa memblokir porting utama.

---

## Langkah Eksekusi Fase 0

### Task 0.1: Audit & Instalasi Toolchain Windows (Opsi A MSVC)

**Files:**
- Run: `scripts/setup-windows-env.ps1`

- [ ] **Step 1: Jalankan audit awal**
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-windows-env.ps1 -CheckOnly
  ```
  Pastikan laporan menampilkan `Windows 11`, CPU AVX2, `git`, `winget`, status `rust-anything` skill di Antigravity (`~/.agents/skills/rust-anything` dan `~/.gemini/config/skills/rust-anything`), dan daftar komponen yang masih `[MISS]`.

- [ ] **Step 2: Pasang Rust Toolchain (`>= 1.85`) + Visual Studio 2022 Build Tools C++**
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-windows-env.ps1 -WithPython
  ```
  Catatan: Tambahkan `-WithTailscale` jika ingin menguji HTTPS Funnel sekaligus. Tunggu proses `winget` selesai.

- [ ] **Step 3: Verifikasi di sesi shell baru / refresh PATH**
  ```powershell
  $env:Path = [System.Environment]::GetEnvironmentVariable("Path","Machine") + ";" + [System.Environment]::GetEnvironmentVariable("Path","User")
  rustc --version
  cargo --version
  rustup show active-toolchain
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-windows-env.ps1 -CheckOnly
  ```
  Expected: `rustc` versi `>= 1.85.0` dengan triple `x86_64-pc-windows-msvc`, Visual Studio Build Tools C++ `[PASS]`, skill Antigravity `[PASS]`.

---

### Task 0.2: Siapkan Branch Porting & Orca Orchestration Run

**Files:**
- Modify: `docs/windows-port/PROGRESS_LEDGER.md` (catat Branch & Run ID)

- [ ] **Step 1: Buat branch kerja dari `main`**
  Pastikan belum ada perubahan `.rs` lalu buat branch `feat/windows-native-port`:
  ```powershell
  git checkout -b feat/windows-native-port
  git status --short
  ```

- [ ] **Step 2: Inisialisasi Orca Orchestration Run**
  ```powershell
  $orca = if ($env:ORCA_CLI_COMMAND) { $env:ORCA_CLI_COMMAND } else { 'C:\Users\CT ARSA\AppData\Local\Programs\orca\resources\bin\orca.exe' }
  & $orca orchestration run-create --environment local --objective "Windows native port for pc-mcp (Opsi A MSVC + raw Win32 FFI)" --json
  ```
  Simpan `runId` hasil perintah di `docs/windows-port/PROGRESS_LEDGER.md`.

- [ ] **Step 3: Dry-run peluncur Wave 1**
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\orchestrate-wave.ps1 -Wave 1 -DryRun
  ```
  Expected: Menampilkan persis 2 perintah paralel dengan `--agent antigravity --model gemini-4-hydrogen --effort medium` dan `--agent grok --model grok-4.7 --effort xhigh` serta `--worktree new-child`.

- [ ] **Step 4: Siap meluncurkan Wave 1**
  Perbarui status Fase 0 di [PROGRESS_LEDGER.md](PROGRESS_LEDGER.md) menjadi `DONE`, lalu lanjut ke [01-wave1-metal-and-static.md](01-wave1-metal-and-static.md).
