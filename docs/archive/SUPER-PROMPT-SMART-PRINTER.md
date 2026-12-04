# Super Prompt: MyEkalliptus Smart Printer Otomatis (OpenWA + Approval Queue + HP Smart Tank 583 Wi-Fi + Finance ACID)

> **Cara pakai**: Buka workspace `C:\dev\erp-ekalliptus` di Antigravity (atau ZCode), lalu arahkan agent untuk membaca dokumen ini bersama `zcode-erp.md` dan `lanjutin-sesi.md` dan mengeksekusi bertahap sesuai Fase 1 sampai Fase 6.

---

## 0. Instruksi Pembuka untuk Agent Eksekutor

Baca terlebih dahulu dua file konteks utama berikut sebelum menyentuh kode apa pun:
1. `C:\dev\erp-ekalliptus\zcode-erp.md` (arsitektur Neon 5 layanan, aturan teknis, desain Eucalyptus Precision)
2. `C:\dev\erp-ekalliptus\lanjutin-sesi.md` (posisi terakhir repo, jebakan environment Windows, protokol SQL & deploy)

Bangun fitur **Smart Printer Otomatis** end-to-end pada ekosistem **MyEkalliptus** (`C:\dev\erp-ekalliptus`) dengan alur utama:
1. Customer mengirim file yang ingin dicetak ke nomor **WhatsApp Bisnis khusus** via **OpenWA** (`@open-wa/wa-automate` di PC lokal).
2. Bridge lokal meneruskan file ke backend cloud **MyEkalliptus (`erpapi`)** yang menyimpannya ke Neon Private Storage (`assets`), mencatat antrean di Postgres (`print_jobs`), serta memicu **Neon Realtime** dan **FCM Push Notification** ke perangkat Owner/Staff.
3. Operator membuka **Web Command Center (`apps/web`)** atau **Flutter Mobile (`apps/mobile`)**, meninjau file/pengirim/estimasi biaya, mengatur opsi cetak (ukuran kertas, warna/hitam-putih, kualitas, jumlah salinan, rentang halaman, auto-finance), lalu menekan **Approve & Print** atau **Tolak**.
4. **Local Print Bridge** di PC lokal (yang satu Wi-Fi dengan printer) mengambil job `approved` secara atomik, merender menjadi **PWG Raster**, dan mencetak langsung ke **HP Smart Tank 583** via **IPP 2.0 Wi-Fi**, lalu melaporkan status selesai/gagal ke cloud.
5. Backend memicu **auto-reply WhatsApp** via outbox transaksional dan (jika opsi kas aktif) membukukan pemasukan jasa cetak secara **ACID** ke modul **Finance** (`finance_transactions` + `finance_accounts.balance`).

---

## 1. Aturan Wajib Proyek (Tidak Boleh Dilanggar)

1. **Nominal Uang**: Semua nominal harga satuan, biaya tambahan, estimasi total, dan total transaksi **WAJIB `BIGINT` Rupiah bulat** di PostgreSQL, Drizzle, Zod contracts, backend API, Web, dan Flutter. Dilarang memakai float/double untuk uang.
2. **Transaksi ACID & Row Lock**:
   - Claim job printer oleh Local Print Agent wajib atomik (`FOR UPDATE SKIP LOCKED`) agar tidak pernah terjadi double-print.
   - Pembukuan ke `finance_transactions` dan update `finance_accounts.balance` wajib di dalam `db.transaction(...)` dengan `.for('update')` pada baris akun kas yang dituju.
   - Setiap mutasi status print job, device, pricing rule, dan pembukuan finance wajib menulis `audit_logs` (`actor_id`, `platform`, `module`, `action`, `entity_id`, `before_data`, `after_data`).
3. **Zero Em Dash**: Dilarang keras menggunakan karakter Unicode em dash (`\u2014`) di kode, komentar, UI copy, maupun dokumentasi. Gunakan tanda hubung biasa `-`, titik dua `:`, atau panah `->`.
4. **Keamanan & Rahasia**:
   - Dilarang menulis isi `.env.local` atau `.secrets/` ke dalam dokumen, komentar, atau kode klien.
   - Endpoint mesin (`/api/print-agent/*`) tidak boleh memakai session user biasa dan wajib memakai token mesin khusus (`X-Print-Agent-Token`) yang diverifikasi terhadap hash SHA-256 di database menggunakan `crypto.timingSafeEqual`.
   - Dokumen customer di Neon Storage (`print-jobs/...`) wajib private, tunduk pada ACL `authorizeStorageDownload` (`printer:view`), dan memiliki masa retensi otomatis (`storage_expires_at`, default 24 jam setelah selesai/ditolak/gagal).
5. **Hono Middleware Ordering (`functions/erpapi/src/index.ts`)**:
   - Route user (`/api/print/*`) **WAJIB** didaftarkan **SETELAH** `app.use('/api/*', apiAuth)`.
   - Route mesin (`/api/print-agent/*`) **WAJIB** dimasukkan ke skip list `apiAuth` dan dilindungi middleware `printAgentAuth` tersendiri.
6. **Migrasi Skema Postgres (Hindari Jebakan `drizzle-kit push`)**:
   - Di environment ini `npm run db:push` sering memicu prompt interaktif karena drift hantu `finance_categories_name_kind_uq`. Tetap perbarui `packages/db/src/schema.ts` sebagai sumber kebenaran TypeScript, lalu terapkan DDL idempoten (`CREATE TABLE IF NOT EXISTS ...`) ke `DATABASE_URL_UNPOOLED` menggunakan script Node `pg.Pool` (`node --env-file=.env.local ...`), kemudian jalankan `npm run db:seed` / seed idempoten.
7. **Kepatuhan Desain & Animasi**:
   - Web dan Flutter wajib mengikuti token **Eucalyptus Precision** (`packages/tokens/design-tokens.json`), mendukung mode Light/Dark, menyediakan shimmer skeleton saat loading, serta mematuhi `prefers-reduced-motion: reduce` / `MediaQuery.disableAnimationsOf(context)`.
   - Di Flutter `floating_nav_shell.dart`, jaga agar tab utama tetap ringkas (`<= 4` tab utama; letakkan modul Printer di Quick Action Center / menu operasional atau sub-route terintegrasi tanpa memecah shell).
8. **Verifikasi Tanpa Membuang Kertas/Tinta**:
   - Pengujian otomatis dan E2E hanya boleh menggunakan `--dry-run` / IPP `Validate-Job` (`0x0000 successful-ok`), bukan `Print-Job` fisik, kecuali dijalankan secara sadar saat uji terima akhir bersama pengguna.

---

## 2. Fakta Lingkungan & Aset Printer yang Sudah Terverifikasi

Gunakan fakta perangkat keras dan skrip berikut agar tidak mengulang riset dari nol:

- **Printer Target**: `HP Smart Tank 583` (`HP Smart Tank 580-590 series [83D5C2]`, `printer-name`: `HP83D5C2`).
- **Konektivitas Wi-Fi**: IP `192.168.0.5`, mDNS `HP48EA6283D5C2.local`, port IPP `631` (`/ipp/print`).
- **Kendala Firmware Kritis (Sudah Terbukti Live)**:
  - `pdf-versions-supported: "none"` -> Printer **menolak** `application/pdf` mentah lewat IPP dengan status `0x040a client-error-document-format-not-supported`.
  - Printer **menerima** `image/pwg-raster` (`srgb_8`, `sgray_8` pada `300x300 dpi` dan `600x600 dpi`, sudah lulus `Validate-Job` `0x0000`) dan `image/jpeg` (`--raw-jpeg`, juga lulus `Validate-Job` `0x0000`).
- **Engine Cetak Lokal yang Sudah Jadi & Terverifikasi**:
  Tersedia skill global siap pakai di `C:\Users\ekalliptus\.gemini\config\skills\hp-wifi-printer\scripts\`:
  - `ipp.mjs` (encode/decode IPP 2.0: `getPrinterAttributes`, `validateJob`, `printJob`, `getJobs`, `getJobAttributes`, `cancelJob`, dukungan borderless `media-col`)
  - `discover.mjs` (discovery Wi-Fi via cache -> mDNS + WS-Discovery -> `/24` subnet scan)
  - `pwg-raster.mjs` (encoder/decoder PWG 5102.4 PackBits RLE + media size registry termasuk `a4`, `f4`/`folio`, `letter`, `legal`, `4x6`, `5x7`)
  - `render.mjs` & `render-pages.ps1` (pipeline render `.pdf` via WinRT `Windows.Data.Pdf.PdfDocument`, gambar via `System.Drawing` + EXIF rotation, `.html`/`.md`/`.txt` via headless Chrome `--print-to-pdf`)
  - **Instruksi Reuse**: Adaptasi/salin modul engine ini ke dalam workspace `services/print-bridge/src/printer/` (atau impor terstruktur) supaya repo `C:\dev\erp-ekalliptus` berdiri sendiri (self-contained) tanpa bergantung path user lain di mesin berbeda.
- **Konversi Office (`.docx`, `.xlsx`, `.pptx`)**:
  - Di Windows host ini LibreOffice belum tentu terpasang. Jika `soffice.exe` tersedia, konversi headless ke `.pdf`. Jika tidak tersedia, `services/print-bridge` harus melaporkan error ramah yang jelas di WhatsApp dan UI agar customer/operator mengirim ulang dalam format PDF atau gambar.

---

## 3. Arsitektur Target & Alur Data End-to-End

```text
[Customer WhatsApp]
   │  Kirim PDF / Gambar / Teks / Dokumen ke Nomor WA Bisnis Khusus
   ▼
[Local Print Bridge: services/print-bridge/ (PC Windows satu Wi-Fi dgn Printer)]
   ├─ OpenWA Worker (@open-wa/wa-automate + Chrome lokal, multiDevice: true)
   │    • Filter otomatis: chat personal (!isGroupMsg && !fromMe && !== 'status@broadcast')
   │    • Abaikan stiker, voice note/audio, video, polling, pesan tanpa media
   │    • Terima: PDF, JPG/PNG/BMP/WEBP/TIFF, TXT, dan Office (DOCX/XLSX/PPTX)
   │    • Deduplikasi berdasarkan wa_message_id
   │    • Minta presigned upload ke erpapi -> upload file ke Neon Storage -> POST /api/print-agent/ingest
   │
   ├─ Printer Worker (IPP 2.0 + PWG Raster)
   │    • Heartbeat berkala (30s): status printer (idle/processing/stopped), paper ready, level tinta C/M/Y/K, status OpenWA
   │    • Poll / listen event job `approved` -> POST /api/print-agent/jobs/claim-next (atomik)
   │    • Download file via presigned URL -> validasi halaman & render PWG Raster -> kirim IPP Print-Job ke 192.168.0.5
   │    • Pantau Get-Job-Attributes sampai selesai -> lapor `printed` atau `failed` ke erpapi
   │    • Hapus file kerja lokal di blok `finally`
   │
   └─ Outbox WA Worker
        • Ambil item pending dari erpapi (atau terima via heartbeat/poll)
        • Kirim balasan WA via OpenWA (`received`, `printing`, `printed`, `rejected`, `failed`)
        • Lapor hasil kirim (`sent` / `failed` + retry backoff) ke erpapi

[Cloud Backend: functions/erpapi/ (Neon Functions - Hono)]
   • printPlugin (/api/print/*)        : Antrean, detail, preview presigned URL, approve, reject, mark-paid, pricing, devices
   • printAgentPlugin (/api/print-agent/*) : Heartbeat, ingest WA, claim-next, update status, outbox WA, cleanup expired files
   • Neon Postgres                     : print_devices, print_jobs, print_pricing_rules, print_wa_outbox, finance_transactions
   • Neon Storage (bucket: assets)     : prefix `print-jobs/<yyyy-mm>/<job-id>/<filename>`
   • Neon Realtime (`erp:printer`)     : update live antrean & status printer ke Web dan Flutter
   • FCM Push (`services/notify.ts`)   : notifikasi instan ke Owner/Staff saat job baru `pending_approval` masuk atau `failed`

[Client Apps]
   • Web Command Center (apps/web)     : Halaman `/printer` (Antrean Approval, Preview PDF/Gambar, Pengaturan Cetak & Harga, Status Tinta/Printer, Posting Kas)
   • Flutter Mobile (apps/mobile)      : Layar Printer Queue & Approval + Preview + Push Notification deep-link ke `/printer`
```

---

## 4. Desain Skema Database (`packages/db/src/schema.ts`)

Tambahkan 4 tabel baru berikut dan perluas `audit_logs.platform` constraint (`platform IN ('web', 'flutter', 'system', 'print_agent')` jika diperlukan, atau tetap gunakan `'system'` untuk aksi bridge agar kompatibel dengan data lama):

### 4.1 `print_devices`
Menyimpan perangkat PC Print Bridge dan status printer Wi-Fi terakhir:
- `id`: `uuid` PK `defaultRandom()`
- `device_code`: `text` NOT NULL UNIQUE (contoh: `'TOKO-UTAMA-01'`)
- `name`: `text` NOT NULL (contoh: `'PC Kasir - HP Smart Tank 583'`)
- `agent_token_hash`: `text` NOT NULL (SHA-256 hex dari raw agent token; tidak pernah dikembalikan ke client setelah dibuat)
- `printer_model`: `text`
- `printer_ip`: `text`
- `printer_uri`: `text`
- `printer_state`: `text` NOT NULL DEFAULT `'unknown'` (`'idle' | 'processing' | 'stopped' | 'offline' | 'unknown'`)
- `printer_state_reasons`: `text`
- `media_ready`: `text`
- `ink_levels`: `jsonb` (array `[{ name, level, color }]`)
- `wa_connected`: `boolean` NOT NULL DEFAULT `false`
- `wa_phone_number`: `text`
- `auto_reply_enabled`: `boolean` NOT NULL DEFAULT `true`
- `last_heartbeat_at`: `timestamp with time zone`
- `is_active`: `boolean` NOT NULL DEFAULT `true`
- `created_at`: `timestamp with time zone` NOT NULL DEFAULT `now()`

### 4.2 `print_pricing_rules`
Matriks tarif jasa cetak dalam `BIGINT` Rupiah bulat:
- `id`: `uuid` PK `defaultRandom()`
- `paper_size`: `text` NOT NULL (`'a4' | 'f4' | 'letter' | 'legal' | 'a5' | '4x6' | '5x7'`)
- `color_mode`: `text` NOT NULL (`'mono' | 'color'`)
- `price_per_page`: `bigint` NOT NULL CHECK (`price_per_page >= 0`)
- `is_active`: `boolean` NOT NULL DEFAULT `true`
- `updated_by`: `uuid` REFERENCES `employees(id)`
- `updated_at`: `timestamp with time zone` NOT NULL DEFAULT `now()`
- UNIQUE constraint: `(paper_size, color_mode)`

Default seed yang disarankan (bisa diubah dari UI oleh `owner`/`finance`):
- `a4` + `mono`: `500`
- `a4` + `color`: `1500`
- `f4` + `mono`: `700`
- `f4` + `color`: `2000`
- `letter` + `mono`: `500`
- `letter` + `color`: `1500`
- `legal` + `mono`: `700`
- `legal` + `color`: `2000`
- `a5` + `mono`: `400`
- `a5` + `color`: `1000`
- `4x6` + `color`: `3000`
- `4x6` + `mono`: `2000`
- `5x7` + `color`: `5000`
- `5x7` + `mono`: `3500`

### 4.3 `print_jobs`
Tabel inti antrean cetak:
- `id`: `uuid` PK `defaultRandom()`
- `job_code`: `text` NOT NULL UNIQUE (contoh: `PRT-20261125-0001`)
- `device_id`: `uuid` REFERENCES `print_devices(id)`
- `source`: `text` NOT NULL DEFAULT `'whatsapp_openwa'` CHECK (`source IN ('whatsapp_openwa', 'manual_upload')`)
- `wa_message_id`: `text` UNIQUE (nullable untuk upload manual; mencegah duplikat ingest)
- `wa_chat_id`: `text` (mis. `62812xxxx@c.us`)
- `sender_phone`: `text` NOT NULL
- `sender_name`: `text` NOT NULL DEFAULT `''`
- `customer_note`: `text` (caption pesan WA jika ada)
- `original_filename`: `text` NOT NULL
- `mime_type`: `text` NOT NULL
- `file_size_bytes`: `integer` NOT NULL
- `page_count`: `integer` NOT NULL DEFAULT `1` CHECK (`page_count >= 1`)
- `storage_object_key`: `text` (di-set `null` setelah file dihapus oleh TTL cleanup)
- `storage_expires_at`: `timestamp with time zone`
- `status`: `text` NOT NULL DEFAULT `'pending_approval'` CHECK (`status IN ('pending_approval', 'approved', 'printing', 'printed', 'rejected', 'failed', 'cancelled')`)
- **Opsi Cetak**:
  - `paper_size`: `text` NOT NULL DEFAULT `'a4'`
  - `color_mode`: `text` NOT NULL DEFAULT `'color'` CHECK (`color_mode IN ('color', 'mono', 'auto')`)
  - `quality`: `text` NOT NULL DEFAULT `'normal'` CHECK (`quality IN ('draft', 'normal', 'high')`)
  - `dpi`: `integer` NOT NULL DEFAULT `300` CHECK (`dpi IN (300, 600)`)
  - `copies`: `integer` NOT NULL DEFAULT `1` CHECK (`copies BETWEEN 1 AND 99`)
  - `page_range`: `text` (nullable, contoh `'1-3,5'`)
  - `orientation`: `text` NOT NULL DEFAULT `'auto'` CHECK (`orientation IN ('auto', 'portrait', 'landscape')`)
  - `borderless`: `boolean` NOT NULL DEFAULT `false`
- **Biaya & Integrasi Finance (`BIGINT`)**:
  - `unit_price`: `bigint` NOT NULL DEFAULT `0` CHECK (`unit_price >= 0`)
  - `estimated_total`: `bigint` NOT NULL DEFAULT `0` CHECK (`estimated_total >= 0`)
  - `final_total`: `bigint` NOT NULL DEFAULT `0` CHECK (`final_total >= 0`)
  - `auto_post_finance`: `boolean` NOT NULL DEFAULT `false`
  - `finance_account_id`: `uuid` REFERENCES `finance_accounts(id)`
  - `finance_transaction_id`: `uuid` REFERENCES `finance_transactions(id)`
  - `payment_status`: `text` NOT NULL DEFAULT `'unpaid'` CHECK (`payment_status IN ('unpaid', 'posted')`)
- **Approval & Eksekusi**:
  - `approved_by`: `uuid` REFERENCES `employees(id)`
  - `approved_at`: `timestamp with time zone`
  - `rejected_by`: `uuid` REFERENCES `employees(id)`
  - `rejected_at`: `timestamp with time zone`
  - `rejection_reason`: `text`
  - `ipp_job_id`: `integer`
  - `error_message`: `text`
  - `notify_customer_wa`: `boolean` NOT NULL DEFAULT `true`
  - `claimed_at`: `timestamp with time zone`
  - `started_printing_at`: `timestamp with time zone`
  - `completed_at`: `timestamp with time zone`
  - `created_at`: `timestamp with time zone` NOT NULL DEFAULT `now()`
  - `updated_at`: `timestamp with time zone` NOT NULL DEFAULT `now()`
- Index: `(status, created_at DESC)`, `(device_id, status, created_at ASC)`, `(storage_expires_at)`.

### 4.4 `print_wa_outbox`
Outbox transaksional agar balasan WhatsApp selalu idempoten dan tidak double-send saat retry:
- `id`: `uuid` PK `defaultRandom()`
- `print_job_id`: `uuid` NOT NULL REFERENCES `print_jobs(id)` ON DELETE CASCADE
- `device_id`: `uuid` REFERENCES `print_devices(id)`
- `wa_chat_id`: `text` NOT NULL
- `event_kind`: `text` NOT NULL CHECK (`event_kind IN ('received', 'printing', 'printed', 'rejected', 'failed')`)
- `message_text`: `text` NOT NULL
- `status`: `text` NOT NULL DEFAULT `'pending'` CHECK (`status IN ('pending', 'sent', 'failed', 'skipped')`)
- `attempts`: `integer` NOT NULL DEFAULT `0`
- `last_error`: `text`
- `sent_at`: `timestamp with time zone`
- `created_at`: `timestamp with time zone` NOT NULL DEFAULT `now()`
- UNIQUE constraint: `(print_job_id, event_kind)`

---

## 5. Kontrak RBAC & Validasi (`packages/contracts`)

1. **`packages/contracts/src/rbac.ts`**:
   - Tambahkan `'printer'` ke `ERP_MODULES`.
   - Matrix role di `packages/db/src/seed.ts`:
     - `owner`: semua aksi (`view`, `create`, `update`, `delete`, `approve`, `export`) pada `'printer'`.
     - `finance`: `['printer', 'view']`, `['printer', 'approve']`, `['printer', 'update']` (agar admin kasir/keuangan bisa approve & posting pendapatan cetak).
     - `staff`: `['printer', 'view']`, `['printer', 'create']`, `['printer', 'approve']` (operasional counter cetak).
     - `hr` & `warehouse`: opsional `['printer', 'view']` atau tanpa akses.
2. **`packages/contracts/src/schemas.ts`**:
   - Buat skema Zod ketat untuk:
     - `printIngestSchema`, `printApproveSchema`, `printRejectSchema`, `printPostFinanceSchema`, `printPricingUpsertSchema`, `printDeviceRegisterSchema`, `printHeartbeatSchema`, `printJobResultSchema`, `printOutboxAckSchema`.
   - Validasi seluruh angka uang dengan `z.coerce.bigint().nonnegative()`.
   - Validasi `page_range` dengan regex `^\d+(-\d+)?(,\s*\d+(-\d+)?)*$`.

---

## 6. Backend API (`functions/erpapi`)

Buat dua router di `functions/erpapi/src/modules/printer.ts`:

### 6.1 `printerPlugin` (`/api/print/*`, dilindungi `apiAuth` + RBAC)
- `GET /api/print/overview`: ringkasan antrean (`pending_approval`, `approved`, `printing`, `printed_today`, `unpaid_printed`), daftar `print_devices` beserta status live/heartbeat, serta `pricing_rules`. (`printer:view`)
- `GET /api/print/jobs`: daftar `print_jobs` dengan filter `status`, `payment_status`, `search` (nama pengirim/file/job_code), pagination limit. (`printer:view`)
- `GET /api/print/jobs/:id`: detail lengkap 1 job + outbox WA + status finance link + presigned download/preview URL (hanya jika `storage_object_key` masih ada). (`printer:view`)
- `POST /api/print/jobs/manual`: buat job manual dari file yang diupload via `/api/storage/presign-upload` (category `'print-jobs'`) agar operator bisa uji coba atau cetak file langsung dari UI tanpa WA. (`printer:create`)
- `PATCH /api/print/jobs/:id/approve`:
  - Hanya boleh dari status `pending_approval` (atau `failed` untuk retry).
  - Operator dapat mengoverride `paper_size`, `color_mode`, `quality`, `dpi`, `copies`, `page_range`, `orientation`, `borderless`, `device_id`, `auto_post_finance`, `finance_account_id`, dan `final_total` (jika tidak diisi, hitung ulang otomatis dari `print_pricing_rules` x jumlah halaman efektif x `copies`).
  - Jalankan dalam `db.transaction(...)` dengan `.for('update')` pada `print_jobs`, ubah `status = 'approved'`, tulis `audit_logs`, emit event `'erp:printer'` (`job_approved`). (`printer:approve`)
- `PATCH /api/print/jobs/:id/reject`:
  - Hanya dari `pending_approval` / `approved`. Wajib `rejection_reason`.
  - Dalam transaksi: ubah `status = 'rejected'`, set `storage_expires_at = now() + 24h`, enqueue `print_wa_outbox` (`event_kind = 'rejected'`) jika `notify_customer_wa === true`, tulis `audit_logs`, emit `'erp:printer'`. (`printer:approve`)
- `PATCH /api/print/jobs/:id/cancel`: batalkan job `approved` sebelum diambil/dicetak. (`printer:update`)
- `POST /api/print/jobs/:id/post-finance`:
  - Pembukuan manual 1 klik (atau dipanggil helper yang sama saat auto-post on `printed`).
  - Dalam `db.transaction(...)`:
    - Lock `print_jobs` `.for('update')`. Tolak `409` jika `payment_status === 'posted'` atau `finance_transaction_id !== null` (idempoten).
    - Validasi `final_total > 0n` dan `account_id` aktif (lock `finance_accounts` `.for('update')`).
    - Insert `finance_transactions` (`type: 'income'`, `status: 'posted'`, `reference_type: 'print_job'`, `reference_id: job.id`, `category_id` kategori `'Jasa Cetak & Print'`, `amount: final_total`, `description: 'Cetak ${job.job_code} - ${job.original_filename}'`).
    - Increment `finance_accounts.balance = balance + final_total`.
    - Update `print_jobs`: `payment_status = 'posted'`, `finance_account_id`, `finance_transaction_id`.
    - Tulis `audit_logs` untuk modul `'printer'` dan `'finance'`, emit `'erp:printer'` dan `'erp:finance'`. (`printer:approve` atau `finance:create`)
- `GET /api/print/pricing` & `PUT /api/print/pricing`: kelola tarif per ukuran kertas & warna. (`printer:view` / `printer:update`)
- `GET /api/print/devices` & `POST /api/print/devices`: daftar device & registrasi device baru (mengembalikan raw token **sekali saja** saat dibuat/rotate, simpan SHA-256 hash di `agent_token_hash`). (`printer:view` / `rbac:update`)

### 6.2 `printAgentPlugin` (`/api/print-agent/*`, dilindungi `printAgentAuth`)
Middleware `printAgentAuth` membaca header `X-Print-Agent-Token`, melakukan SHA-256 hex, dan membandingkan dengan `print_devices.agent_token_hash` via `crypto.timingSafeEqual` (plus `is_active = true`).
- `POST /api/print-agent/heartbeat`: update status printer (`printer_model`, `printer_ip`, `printer_uri`, `printer_state`, `printer_state_reasons`, `media_ready`, `ink_levels`, `wa_connected`, `wa_phone_number`, `last_heartbeat_at`). Juga boleh melakukan piggyback cleanup ringan atau mengembalikan jumlah job `approved` dan `pending` outbox agar bridge responsif.
- `POST /api/print-agent/presign-upload`: terbitkan presigned PUT URL untuk prefix `print-jobs/<yyyy-mm>/<uuid>-<safeName>`.
- `POST /api/print-agent/ingest`:
  - Terima metadata pesan WhatsApp + `storage_object_key` + `page_count` yang sudah dihitung bridge (atau default `1` jika non-PDF).
  - Idempoten pada `wa_message_id`: jika `wa_message_id` sudah ada, kembalikan job eksisting (`200`) tanpa membuat duplikat atau mengirim outbox ulang.
  - Hitung `unit_price` dan `estimated_total` awal dari `print_pricing_rules` default (`a4`, `color`).
  - Dalam `db.transaction(...)`:
    - Insert `print_jobs` (`status: 'pending_approval'`, `storage_expires_at: now() + 72h`).
    - Enqueue `print_wa_outbox` (`event_kind: 'received'`) jika `device.auto_reply_enabled`.
    - Panggil `resolveModuleApprovers(tx, 'printer')` + `notifyUsersInTx(...)` untuk kirim FCM Push + in-app notification ("File Print Baru dari WA: <sender> - <filename>").
    - Emit Realtime `'erp:printer'` (`job_created`).
    - Tulis `audit_logs` (`platform: 'system'`).
  - Setelah transaksi commit, panggil `dispatchPendingNotifications()`.
- `POST /api/print-agent/jobs/claim-next`:
  - Jalankan query raw / Drizzle transaction dengan `SELECT ... FROM print_jobs WHERE status = 'approved' AND (device_id IS NULL OR device_id = $deviceId) ORDER BY approved_at ASC LIMIT 1 FOR UPDATE SKIP LOCKED`.
  - Jika ada: update `status = 'printing'`, `device_id = $deviceId`, `claimed_at = now()`, `started_printing_at = now()`, buat presigned download URL (`expiresIn: 600`), enqueue `print_wa_outbox` (`event_kind = 'printing'`) jika enabled, emit `'erp:printer'`.
- `PATCH /api/print-agent/jobs/:id/result`:
  - Hanya dari `status = 'printing'` dan milik `device_id` tersebut.
  - Payload: `outcome: 'printed' | 'failed'`, `ipp_job_id`, `error_message`.
  - Dalam `db.transaction(...)`:
    - Update status jadi `'printed'` atau `'failed'`, set `completed_at = now()`, set `storage_expires_at = now() + 24h`.
    - Jika `outcome === 'printed'` AND `auto_post_finance === true` AND `final_total > 0n` AND `finance_account_id !== null`: jalankan helper posting finance ACID yang sama seperti `POST /api/print/jobs/:id/post-finance`!
    - Enqueue `print_wa_outbox` (`event_kind = outcome`) jika `notify_customer_wa`.
    - Jika `outcome === 'failed'`, kirim FCM Push ke `resolveModuleApprovers(tx, 'printer')`.
    - Emit `'erp:printer'` + tulis `audit_logs`.
- `GET /api/print-agent/wa-outbox/pending`: ambil maksimal 10 pesan `status = 'pending'` untuk device ini.
- `PATCH /api/print-agent/wa-outbox/:id`: tandai `sent` atau `failed` (setelah 3 percobaan gagal tandai `failed`, sebelum 3 biarkan `pending` untuk retry).
- `POST /api/print-agent/cleanup-expired`: cari `print_jobs` yang `storage_object_key IS NOT NULL` dan `storage_expires_at <= now()`, hapus objek dari Neon Storage S3 (`DeleteObjectCommand` di `services/storage.ts`), lalu set `storage_object_key = NULL`.

### 6.3 Penyesuaian `services/security-policy.ts`, `services/storage.ts`, & `services/realtime.ts`
- **`security-policy.ts`**:
  - Di `authorizeStorageDownload`: tambahkan cabang `if (top === 'print-jobs')` -> izinkan jika `hasPermission(input.permissions, 'printer', 'view')`.
  - Di `storage.ts`: tambahkan helper `deleteObject(key)` (S3 `DeleteObjectCommand`) untuk cleanup TTL, dan tambahkan `'print-jobs'` ke skema `presignUploadSchema` di `packages/contracts/src/schemas.ts`.
- **`realtime.ts`**:
  - Tambahkan channel `'erp:printer'` ke tipe channel `erpEventsLiveQuery` dan daftar channel di `modules/realtime.ts` agar Web & Flutter menerima event print secara langsung.

---

## 7. Local Print Bridge (`services/print-bridge/`)

Buat aplikasi/service Node.js TypeScript atau ESM mandiri di `C:\dev\erp-ekalliptus\services\print-bridge\` yang berjalan di PC Windows toko (satu jaringan Wi-Fi dengan HP Smart Tank 583):

### 7.1 Struktur Folder
```text
services/print-bridge/
├── package.json              # @open-wa/wa-automate, dotenv, zod (minimal dependencies)
├── .env.example              # ERP_API_BASE_URL, PRINT_AGENT_TOKEN, PRINTER_HOST (opsional), OPENWA_SESSION_ID, CHROME_PATH
├── README.md                 # Panduan pairing QR OpenWA pertama kali, auto-start Windows Task Scheduler / PM2
└── src/
    ├── index.ts / index.mjs  # Orkestrator 3 loop: OpenWA listener, Print queue worker, Outbox + Heartbeat + Cleanup
    ├── api-client.mjs        # HTTP client ke erpapi dengan header X-Print-Agent-Token & retry
    ├── openwa-worker.mjs     # @open-wa/wa-automate (multiDevice: true, useChrome: true, session persistence)
    ├── doc-inspect.mjs       # Hitung page_count PDF lokal (tanpa render penuh) & deteksi mime/extensi aman
    └── printer/              # Adaptasi mandiri dari skill hp-wifi-printer (ipp.mjs, discover.mjs, pwg-raster.mjs, render.mjs, render-pages.ps1)
```

### 7.2 Aturan OpenWA Worker (Akun Bisnis Khusus - Opsi B)
- Konfigurasi `@open-wa/wa-automate`:
  - `sessionId: process.env.OPENWA_SESSION_ID || 'myekalliptus-print'`
  - `multiDevice: true`
  - `useChrome: true` (otomatis pakai `C:\Program Files\Google\Chrome\Application\chrome.exe` jika tersedia)
  - `headless: process.env.OPENWA_HEADLESS !== 'false'` (saat scan QR pertama kali jalankan dengan `OPENWA_HEADLESS=false` atau tampilkan QR di terminal)
  - `restartOnCrash` yang terkelola rapi (tidak crash-loop tanpa jeda backoff)
- **Filter Pesan Masuk (`onMessage`)**:
  - **Tolak diam-diam (abaikan)**:
    - `message.fromMe === true`
    - `message.isGroupMsg === true`
    - `message.from === 'status@broadcast'`
    - Pesan bukan media (`!message.isMedia && !message.mimetype`)
    - Tipe `sticker`, `ptt` (voice note), `audio`, `video`, `vcard`, `location`
  - **Terima otomatis**:
    - Dokumen/gambar dengan MIME atau ekstensi yang didukung: `.pdf`, `.jpg`, `.jpeg`, `.png`, `.bmp`, `.webp`, `.gif`, `.tif`, `.tiff`, `.txt`, `.md`, `.html`, `.docx`, `.xlsx`, `.pptx`.
    - Batas ukuran file aman (mis. maksimal `25 MB`; jika lewat batas, balas sopan ke WA bahwa file terlalu besar).
  - **Proses Ingest**:
    1. Decrypt media via `wa.decryptMedia(message)` ke buffer / temp file sementara.
    2. Jika PDF, hitung jumlah halaman secara lokal (menggunakan WinRT `PdfDocument` / helper PowerShell cepat) agar estimasi biaya langsung akurat saat masuk antrean!
    3. Minta presigned upload ke `POST /api/print-agent/presign-upload` -> `PUT` ke Neon Storage -> kirim metadata ke `POST /api/print-agent/ingest`.
    4. Hapus temp file lokal di `finally`.

### 7.3 Aturan Printer Worker
- Interval poll/claim job `approved`: setiap `2.5` detik (atau langsung terpicu lebih cepat saat menerima sinyal SSE `'erp:printer'` / `job_approved` dari `/api/realtime/events` atau heartbeat!).
- Saat mendapat job dari `claim-next`:
  1. Download file dari `download_url` ke folder temp OS (`os.tmpdir()`), verifikasi tidak kosong.
  2. Jika `raw-jpeg` tidak aktif (atau untuk PDF/dokumen/multi-opsi), render ke PWG Raster (`image/pwg-raster`) sesuai `paper_size`, `color_mode`, `quality`, `dpi`, `page_range`, `orientation`, `borderless`.
  3. Lakukan `validateJob` lebih dulu sebelum `printJob` untuk memastikan printer tidak sedang error/mismatch.
  4. Kirim `printJob` ke HP Smart Tank 583 (`discover`/`resolvePrinter`), lalu pantau `getJobAttributes` hingga selesai (dengan timeout aman).
  5. Laporkan hasil (`printed` / `failed`) via `PATCH /api/print-agent/jobs/:id/result`.
  6. **WAJIB** bersihkan seluruh temp file di `finally`.
- Pastikan ada mutex/lock in-memory di bridge supaya tidak memproses 2 job print bersamaan jika timer overlap.

---

## 8. Antarmuka Pengguna (Web & Flutter)

### 8.1 Web Command Center (`apps/web`)
- Tambah route `/printer` di `apps/web/src/router.tsx` (lazy-loaded `PrinterPage.tsx`) + skeleton khusus di `Skeleton.tsx` + link navigasi di `AppShell.tsx` (hanya tampil jika user punya `printer:view`) + entry di `CommandPalette.tsx` (`Ctrl+K`).
- Komponen utama `PrinterPage.tsx`:
  1. **Status Bar Printer & Bridge**: indikator Online/Offline (berdasarkan `last_heartbeat_at`), status OpenWA (`Terhubung` / `Terputus`), status HP Smart Tank 583 (`idle`/`processing`/`stopped`), visualisasi 4 level tinta (`C/M/Y/K`), dan kertas siap.
  2. **Tab Antrean Cetak** (filter: `Menunggu Approval`, `Sedang Proses`, `Selesai`, `Ditolak/Gagal`):
     - Menampilkan `job_code`, nama + nomor WA pengirim, nama file, ukuran file, jumlah halaman, estimasi harga `Rp ...`, dan waktu masuk.
     - **Panel Detail & Preview (SlideOver / Split Pane)**:
       - Preview dokumen langsung di browser (gambar pakai `<img>`, PDF pakai `<iframe>` / `<object>` dari presigned download URL yang berlaku 1 jam).
       - Form opsi cetak sebelum Approve: Ukuran Kertas (`A4`, `F4`, `Letter`, `Legal`, `A5`, `4x6`, `5x7`), Warna (`Warna` / `Hitam-Putih`), Kualitas (`Draft` / `Normal` / `High`), DPI (`300` / `600`), Salinan (`1-99`), Rentang Halaman, Orientasi, Borderless.
       - **Ringkasan Biaya**: hitung otomatis `harga satuan x halaman efektif x salinan` (tampil dalam format Rupiah `BIGINT`), boleh diedit manual jika ada diskon/biaya jilid, toggle **Auto-Catat ke Kas saat selesai cetak**, dropdown pilih **Akun Kas** (`cash` / `qris` / `ewallet`), toggle **Balas WA Customer**.
       - Tombol aksi: **Approve & Print** (primary), **Tolak** (dengan alasan cepat), **Catat ke Kas Sekarang** (untuk job `printed` yang `payment_status === 'unpaid'`).
  3. **Tab Tarif Cetak (`print_pricing_rules`)**: tabel edit tarif per ukuran kertas x warna (`BIGINT` Rupiah).
  4. **Tab Perangkat & Bridge**: daftar `print_devices` + modal registrasi device baru (tampilkan raw token sekali dengan tombol salin + panduan `.env`).
- Subscribe `erp:printer` di `apps/web/src/lib/realtime.tsx` agar antrean dan status tinta update otomatis tanpa refresh manual.

### 8.2 Flutter Native Mobile (`apps/mobile`)
- Tambah feature `apps/mobile/lib/features/printer/`:
  - `printer_models.dart`, `printer_repository.dart`, `printer_providers.dart`, `printer_screen.dart`, `printer_job_detail_sheet.dart`.
- Tambah route `/printer` di `apps/mobile/lib/router/app_router.dart` dan akses dari Quick Action Center di `floating_nav_shell.dart` (menjaga `<= 4` tab bottom navigation bar tetap bersih) + badge jumlah job `pending_approval`.
- **FCM Deep-Link**: saat notifikasi FCM dengan `module == 'printer'` diketuk (foreground SnackBar action atau background/terminated tap), arahkan GoRouter ke `/printer` (atau detail job tersebut).
- Fitur di layar Flutter:
  - Header status printer & level tinta CMYK + status OpenWA.
  - Filter status antrean dengan `SliverList.builder` + `ShimmerScope` skeleton.
  - Bottom sheet / layar detail job: lihat info pengirim WA, preview gambar/buka PDF presigned URL, ubah opsi cetak & harga (`int` / Rupiah formatter yang sama dengan `finance`), tombol **Approve & Print**, **Tolak (isi alasan)**, dan **Catat Pemasukan Kas**.

---

## 9. Rencana Eksekusi Bertahap

Kerjakan dan verifikasi secara berurutan per fase:

1. **Fase 1 - Skema Database, Contracts & RBAC**:
   - Update `packages/db/src/schema.ts`, `packages/contracts/src/rbac.ts`, `packages/contracts/src/schemas.ts`, `packages/db/src/seed.ts`.
   - Terapkan SQL DDL tabel baru ke `DATABASE_URL_UNPOOLED` via script Node `pg.Pool` idempoten, jalankan seed idempoten.
   - Verifikasi: `npm run build:db && npm run build:contracts`.

2. **Fase 2 - Backend `erpapi` (User API + Agent API + Storage ACL + Realtime + FCM)**:
   - Implementasi `functions/erpapi/src/modules/printer.ts`, `printAgentAuth`, update `security-policy.ts`, `storage.ts`, `realtime.ts`, `index.ts`.
   - Tambahkan tes E2E baru di `scripts/verify-e2e.mjs` yang menguji:
     - Register device & verifikasi `X-Print-Agent-Token` (401 tanpa token/token salah, 200 dengan token sah).
     - `ingest` idempoten (`wa_message_id` sama tidak menduplikasi job).
     - Presigned download ACL untuk prefix `print-jobs/` (`printer:view` boleh, staff tanpa izin ditolak 403).
     - `approve` -> `claim-next` atomik (panggilan paralel kedua mendapat null/empty, bukan job yang sama) -> `result(printed)` -> verifikasi `finance_transactions` & `finance_accounts.balance` bertambah tepat sesuai `BIGINT` `final_total` + `print_wa_outbox` terbentuk.
     - Cleanup test rows agar DB produksi tetap bersih.
   - Verifikasi: `npm run build:api`, `npm run deploy:neon` (jeda ~20 detik), `npm run verify:e2e`.

3. **Fase 3 - Local Print Bridge (`services/print-bridge/`)**:
   - Port/adaptasi modul IPP 2.0 + PWG Raster dari skill `hp-wifi-printer` ke `services/print-bridge/src/printer/`.
   - Bangun `openwa-worker.mjs`, `doc-inspect.mjs`, `api-client.mjs`, dan `index.mjs` (heartbeat, ingest, claim-next, render & print, outbox WA, cleanup expired).
   - Verifikasi tanpa membuang kertas/tinta: tambahkan mode `--dry-run` di bridge (`PRINT_DRY_RUN=true`) dan uji `discover` + `validateJob` ke `192.168.0.5` (`0x0000`), serta unit test filter pesan OpenWA (memastikan grup, stiker, voice note, dan `fromMe` diabaikan).

4. **Fase 4 - Web Command Center (`apps/web`)**:
   - Implementasi `PrinterPage.tsx`, integrasi API & Realtime `erp:printer`, preview PDF/gambar, editor tarif & device token modal, skeleton loading, Light/Dark parity.
   - Verifikasi: `npm run build` di root (harus `exit 0` tanpa warning chunk besar atau error TypeScript) + uji render browser di `vite dev` / `vite preview` (login -> buka `/printer` -> 0 console error).

5. **Fase 5 - Flutter Mobile (`apps/mobile`)**:
   - Implementasi `features/printer/*`, GoRouter `/printer`, integrasi Quick Action + badge + FCM deep-link, unit/widget test baru di `apps/mobile/test/`.
   - Verifikasi: `flutter analyze` (`0` issue) + `flutter test` (semua test lama + test printer baru lulus).

6. **Fase 6 - Audit Akhir, Deploy & Uji Coba Terkontrol**:
   - Scan zero em dash (`\u2014`) di seluruh file yang diubah/ditambah: harus `0`.
   - Scan rahasia/token tidak ada yang bocor di repo/log.
   - Jalankan full gate: `npm run build`, `npm run verify:e2e`, `flutter analyze`, `flutter test`.
   - Deploy `erpapi` (`npm run deploy:neon`) dan Web (`apps/web/dist` ke Cloudflare Pages `myekalliptus`) bila diizinkan pengguna.
   - Berikan panduan singkat langkah pairing OpenWA QR pertama kali + uji kirim 1 file WA dari HP ke nomor WA bisnis -> approve di MyEkalliptus -> cetak nyata ke HP Smart Tank 583.

---

## 10. Checklist Definisi Selesai (Definition of Done)

- [ ] `packages/db/src/schema.ts` & DB Postgres punya `print_devices`, `print_pricing_rules`, `print_jobs`, `print_wa_outbox` + permission `printer:*`.
- [ ] `erpapi` lolos `npm run build:api` dan `npm run verify:e2e` (termasuk uji E2E print ingest, claim lock, finance ACID posting, outbox WA, dan storage ACL).
- [ ] `services/print-bridge` bisa pairing OpenWA, memfilter chat personal dokumen/gambar (Opsi B), menghitung halaman PDF, memantau tinta HP Smart Tank 583, merender PWG Raster, dan memvalidasi IPP `0x0000` (mode dry-run lulus sebelum uji cetak fisik).
- [ ] `apps/web` punya halaman `/printer` lengkap (preview, approval, edit opsi & tarif, catat kas, status printer/tinta, device management) dan lolos `npm run build`.
- [ ] `apps/mobile` punya fitur approval & kas printer + FCM deep-link dan lolos `flutter analyze` + `flutter test`.
- [ ] Pemindaian karakter em dash (`\u2014`) = `0`, tanpa rahasia/kredensial hardcode, seluruh laporan disertai bukti output command yang benar-benar dijalankan.
