# API Jasa Servis & Work Order

Kontrak yang dibangun di rilis 1.3.8. Ini menggantikan bagian 5 `service-pricing.md` (rancangan awal). Semua nominal uang dalam respons berupa string rupiah bulat (`"100000"`), sama seperti katalog yang ada; dalam request berupa angka bulat. Waktu dalam ISO 8601 UTC dengan milidetik (`2026-12-15T03:12:45.123Z`).

## 1. Katalog kasir

`GET /api/finance/pos/catalog` (izin `finance:view`). Respons yang ada ditambah:

- `percent_basis`: `"base"`. Persentase opsi dihitung dari harga jasa dasar saja.
- Setiap item di `products` ditambah `base_minutes`, `difficulty_points`, `diagnosis_required`, `service_category` (`{ "code", "name" }` atau `null`), dan `modifier_groups` (array kosong untuk produk). Untuk jasa, `sell_price` adalah harga jasa dasar.

```json
{
  "id": "6f1c...", "sku": "SVC-GANTI-KEYBOARD", "name": "Ganti Keyboard", "unit": "jasa",
  "item_type": "service", "sell_price": "100000", "allow_custom_price": false,
  "base_minutes": 60, "difficulty_points": 2, "diagnosis_required": false,
  "service_category": { "code": "hardware", "name": "Hardware & Upgrade" },
  "modifier_groups": [
    {
      "id": "a01d...", "code": "keyboard_mount", "name": "Tipe Pemasangan Keyboard",
      "scope": "service", "selection": "single", "required": true, "max_select": null,
      "options": [
        { "id": "b11a...", "code": "clip", "name": "Non-Tanam / Klip", "adjustment_type": "fixed",
          "amount": "0", "percent_bp": 0, "extra_minutes": 0, "difficulty_points": 0, "is_default": true },
        { "id": "b11b...", "code": "screwed", "name": "Tanam Baut / Bongkar Mainboard", "adjustment_type": "fixed",
          "amount": "100000", "percent_bp": 0, "extra_minutes": 60, "difficulty_points": 2, "is_default": false }
      ]
    }
  ]
}
```

Grup dan opsi hanya yang aktif, sudah urut tampilan. Klien mengubah `sell_price` dan `amount` ke angka lalu memanggil `priceService` dari `@ekalliptus/contracts/service-pricing` (Web) atau salinan Dart-nya (Android).

## 2. Aturan alur kasir

- Keranjang tanpa jasa dibayar seperti sekarang lewat `POST /api/finance/pos/sales`.
- Keranjang yang berisi jasa dibayar lewat `POST /api/finance/pos/work-orders` dengan `checkout`. Kasir mengisi data penerimaan (nama, perangkat, keluhan). Produk lain di keranjang ikut sebagai `parts`, dengan harga katalog.
- "Tunggu Diagnosa" membuat work order `pending_diagnosis` tanpa pembayaran. Setelah teknisi memeriksa, kasir membuka order itu, menyesuaikan opsi, lalu menagih lewat `POST /api/finance/pos/work-orders/{id}/invoice`.
- Diskon dan pajak belum berlaku untuk work order.

## 3. Bentuk baris (request)

```json
{
  "service_id": "6f1c...",
  "option_ids": ["b11b...", "c22a..."],
  "customer_supplied_part": false,
  "technician_note": "Tombol A, S, D mati",
  "parts": [{ "inventory_item_id": "e44e...", "qty": 1 }]
}
```

- `option_ids` divalidasi dengan aturan yang sama dengan `priceService`: grup wajib terisi, grup `single` paling banyak satu, `max_select` dihormati, tidak ada id ganda atau id dari layanan lain. Pelanggaran dijawab 400 dengan pesan yang sama.
- `parts`: produk (`item_type = 'product'`) untuk dipasang pada jasa ini, harga `sell_price` katalog, stok dipotong saat dibayar. `customer_supplied_part: true` berarti pelanggan membawa sparepart sendiri.
- `technician_note` maksimal 500 karakter.

## 4. Endpoint

| Metode dan jalur | Izin | Fungsi |
|---|---|---|
| `GET /api/finance/pos/work-orders?status=&limit=30&offset=0` | `finance:view` | daftar, terbaru dulu; `status` salah satu status atau `open` (`pending_diagnosis`, `in_progress`, `ready`) |
| `GET /api/finance/pos/work-orders/{id}` | `finance:view` | detail |
| `POST /api/finance/pos/work-orders` | `finance:create` | buka order, bisa langsung dibayar |
| `POST /api/finance/pos/work-orders/{id}/invoice` | `finance:create` | ganti baris dengan hasil diagnosa lalu tagih |
| `POST /api/finance/pos/work-orders/{id}/status` | `finance:create` | ubah status ke `in_progress`, `ready`, atau `cancelled` |
| `GET /api/finance/pos/modifier-groups` | Owner | semua grup dan opsi, termasuk yang nonaktif |
| `PATCH /api/finance/pos/modifier-options/{id}` | Owner | ubah nama, nominal, durasi, poin, atau status aktif opsi |

### POST `/api/finance/pos/work-orders`

```json
{
  "request_id": "9b2f6a40-3c1d-4f6e-9a8b-0d1e2f3a4b5c",
  "status": "in_progress",
  "customer_name": "Budi Santoso",
  "customer_phone": "081234567890",
  "device_label": "Asus VivoBook X441",
  "device_serial": "K8N0CV123",
  "complaint": "Beberapa tombol keyboard mati",
  "received_with": "Charger",
  "technician_id": null,
  "lines": [ { "service_id": "6f1c...", "option_ids": ["b11b..."], "customer_supplied_part": false, "technician_note": null, "parts": [] } ],
  "parts": [{ "inventory_item_id": "f00d...", "qty": 1 }],
  "checkout": { "account_id": "acc1...", "payment_method": "cash", "paid_amount": 300000, "warehouse_id": null, "expected_total": 285000 }
}
```

| Field | Aturan |
|---|---|
| `request_id` | UUID v4, opsional. Dikirim ulang: order yang sudah ada dikembalikan dengan status 200, tanpa membuat atau menagih lagi |
| `status` | `in_progress` atau `pending_diagnosis` |
| `customer_name` | 2 sampai 120 karakter |
| `customer_phone` | opsional, maksimal 32 karakter |
| `device_label` | 2 sampai 120 karakter |
| `device_serial`, `received_with` | opsional, maksimal 80 dan 300 karakter |
| `complaint` | 3 sampai 1000 karakter |
| `technician_id` | opsional, karyawan aktif |
| `lines` | 1 sampai 20 baris jasa |
| `parts` | opsional, produk yang tidak terkait jasa tertentu |
| `checkout` | hanya untuk `in_progress`; ditolak 400 pada `pending_diagnosis` |
| `checkout.expected_total` | total yang dilihat kasir. Berbeda dari hitungan server: 409 `{ "error", "expected_total", "actual_total" }` |
| `checkout.account_id`, `payment_method`, `paid_amount`, `warehouse_id` | sama dengan `POST /api/finance/pos/sales` (aturan tipe akun berlaku) |

Respons `201` (atau `200` bila `request_id` dikirim ulang):

```json
{ "work_order": { }, "sale": null, "low_stock_alerts": [] }
```

`sale` berbentuk sama dengan respons `POST /api/finance/pos/sales` (`sale`), atau `null` bila tidak ada pembayaran. Bila total order Rp 0, order langsung `invoiced` tanpa penjualan dan `checkout` boleh dihilangkan.

### POST `/api/finance/pos/work-orders/{id}/invoice`

```json
{ "lines": [ ], "parts": [ ], "checkout": { "account_id": "...", "payment_method": "qris", "paid_amount": null, "warehouse_id": null, "expected_total": 450000 } }
```

Baris lama diganti seluruhnya. Hanya untuk status `pending_diagnosis`, `in_progress`, `ready`; selain itu 409. `checkout` wajib bila total lebih dari Rp 0. Respons `200` berbentuk sama dengan pembuatan order.

### POST `/api/finance/pos/work-orders/{id}/status`

```json
{ "status": "cancelled", "cancel_reason": "Pelanggan batal setelah diagnosa" }
```

`cancel_reason` wajib untuk `cancelled` (3 sampai 300 karakter). Order `invoiced` atau `cancelled` tidak bisa diubah (409). Respons `{ "work_order": { } }`.

### PATCH `/api/finance/pos/modifier-options/{id}`

```json
{ "name": "Tanam Baut", "amount": 120000, "extra_minutes": 60, "difficulty_points": 2, "is_active": true }
```

Semua field opsional. `amount` hanya untuk opsi `fixed`, `percent_bp` (1 sampai 100000) hanya untuk opsi `percent`. Mengubah opsi tidak mengubah order lama. Respons `{ "option": { } }`.

## 5. Bentuk work order (respons)

```json
{
  "id": "0a1b...", "wo_number": "WO-261215-7F3A", "status": "invoiced",
  "customer_name": "Budi Santoso", "customer_phone": "081234567890",
  "device_label": "Asus VivoBook X441", "device_serial": "K8N0CV123",
  "complaint": "Beberapa tombol keyboard mati", "received_with": "Charger",
  "technician_id": null, "technician_name": null, "created_by_name": "Kasir Uji",
  "estimate_min": "285000", "estimate_max": "285000", "total_amount": "285000",
  "total_minutes": 185, "difficulty_points": 7,
  "sale_id": "3e4f...", "sale_number": "POS-261215-1A2B", "cancel_reason": null,
  "created_at": "2026-12-15T03:12:45.123Z", "updated_at": "2026-12-15T03:12:45.123Z", "invoiced_at": "2026-12-15T03:12:45.123Z",
  "items": [
    {
      "id": "1c2d...", "line_kind": "service_labor", "inventory_item_id": "6f1c...", "labor_item_id": null,
      "sku": "SVC-GANTI-KEYBOARD", "item_name": "Ganti Keyboard", "qty": 1,
      "base_price": "100000", "unit_price": "200000", "line_total": "200000",
      "customer_supplied_part": true, "minutes": 120, "difficulty_points": 4, "technician_note": null,
      "modifiers": [
        { "modifier_option_id": "b11b...", "group_name": "Tipe Pemasangan Keyboard", "option_name": "Tanam Baut / Bongkar Mainboard",
          "adjustment_type": "fixed", "amount": "100000", "percent_bp": 0, "price_delta": "100000", "extra_minutes": 60, "difficulty_points": 2 }
      ]
    },
    { "id": "2d3e...", "line_kind": "sparepart", "inventory_item_id": "f00d...", "labor_item_id": null, "sku": "MOUSE-01",
      "item_name": "Mouse Wireless", "qty": 1, "base_price": "85000", "unit_price": "85000", "line_total": "85000",
      "customer_supplied_part": false, "minutes": 0, "difficulty_points": 0, "technician_note": null, "modifiers": [] }
  ]
}
```

`modifiers` memuat semua opsi yang dipilih, termasuk yang Rp 0, urut sesuai tampilan. Struk hanya mencetak yang `price_delta` bukan `"0"`. `estimate_min` dan `estimate_max` sama dengan `total_amount` kecuali pada `pending_diagnosis`, yang memakai rentang semua pilihan opsi ditambah harga sparepart.

## 6. Penjualan

Setiap item di `sale.items` (respons `POST /api/finance/pos/sales`, `GET /api/finance/pos/sales`, dan penjualan dari work order) ditambah `work_order_item_id` (atau `null`) dan `modifiers` (array, kosong untuk item biasa) dengan bentuk seperti di atas. Baris jasa Rp 0 tidak masuk penjualan; ia tetap ada di work order. Struk PDF mencetak opsi yang bernilai di bawah baris jasanya.

## 7. Galat

| Status | Kapan |
|---|---|
| 400 | input tidak valid (`{ "formErrors", "fieldErrors" }`) atau pilihan opsi tidak sah (`{ "error" }`) |
| 403 | bukan Owner pada endpoint Owner |
| 404 | work order, jasa, opsi, atau produk tidak ditemukan |
| 409 | harga berubah (`expected_total` berbeda), atau status order tidak mengizinkan tindakan |

## 8. Pembayaran QRIS (konfirmasi otomatis)

Kasir membuka pembayaran QRIS untuk total penjualan, dan QR meminta **nominal yang persis sama** dengan tagihan; tidak ada kode unik, diskon, maupun biaya tambahan. Aplikasi **Ekalliptus Pay Relay** di HP merchant (proyek sendiri: `C:\dev\ekalliptus-pay-relay`, satu aplikasi untuk semua proyek, EL-Saver dan ERP) membaca notifikasi kredit QRIS dari aplikasi DANA, lalu mengirim nominalnya ke webhook. Layar kasir menanyakan status tiap 2 detik dan membukukan penjualan sendiri begitu statusnya `paid`.

Karena nominalnya pas, pembayaran bisa tidak bisa dibedakan dari pembayaran lain yang bernilai sama. Server menandai pembayaran dengan `auto_match`: `true` hanya bila nominalnya bulat ribuan, secret relay terpasang, dan tidak ada pembayaran lain bernilai sama dalam 30 menit terakhir (termasuk yang dibatalkan). Hanya pembayaran `auto_match` yang dicocokkan dengan webhook. Pembayaran lain tetap bisa dibayar dengan QR yang sama dan dikonfirmasi manual oleh kasir setelah memeriksa mutasi DANA.

| Endpoint | Izin | Keterangan |
|---|---|---|
| `POST /api/finance/pos/qris-payments` `{ "amount": 50000 }` | `finance:create` | 201 `{ id, amount, gross_amount, unique_code, auto_match, status, qris, merchant_name, expires_in_seconds }`; `amount` = `gross_amount`. Minimal 1000. 503 bila `POS_STATIC_QRIS` kosong |
| `GET /api/finance/pos/qris-payments/{id}` | pemilik (kasir pembuatnya) | `status`: `pending`, `paid`, `cancelled`, atau `expired` (pending lebih dari 30 menit); `confirmed_via`: `relay` atau `cashier`; `sale_id` |
| `POST /api/finance/pos/qris-payments/{id}/cancel` | pemilik | pending jadi `cancelled`; 409 bila uang sudah masuk. Nominal yang pernah dipakai tidak otomatis dicocokkan lagi selama 30 menit |
| `POST /api/public/qris/webhook` | tanpa login, HMAC | dari aplikasi Ekalliptus Pay Relay; lihat di bawah |
| `GET /api/finance/pos/qris?amount=` | `finance:create` | QRIS dinamis untuk satu nominal; dipakai aplikasi 1.3.10 |

Penjualan (`POST /api/finance/pos/sales`) dan checkout work order (`checkout.qris_payment_id`) menerima `qris_payment_id`. Server mengunci pembayaran itu dan menjawab 409 bila sudah dipakai, dibatalkan, kedaluwarsa, bukan milik kasir, nominalnya berbeda dari total, atau `paid_amount` bukan total. Penjualan dicatat sebesar tagihan (`total_amount` = `paid_amount`, kembalian 0, tanpa diskon). Bila HP belum melaporkan, kasir tetap bisa mengonfirmasi manual; pembayaran lalu tercatat `confirmed_via: "cashier"`. Satu pembayaran hanya untuk satu penjualan.

Webhook: body `{ "gross_amount": "50000", "status": "settlement", "timestamp": 1797300000, "nonce": "<8-128 karakter>", "signature": "<hex>" }` (`order_id` boleh dikosongkan). `signature` = HMAC-SHA256 dengan `QRIS_WEBHOOK_SECRET` atas `order_id|gross_amount|status|timestamp|nonce`, kontrak yang sama dengan server EL-Saver. Jawaban: 200 `{ paid: true }` bila cocok dengan pembayaran `auto_match` yang menunggu (dibuat 30 menit terakhir, dan tidak lebih baru dari `timestamp` sinyal); 404 bila tidak ada yang cocok (termasuk uang untuk EL-Saver); 403 untuk tanda tangan salah, nonce tidak sah, atau `timestamp` lebih dari 5 menit dari sekarang; 409 bila nonce sudah pernah diterima; 503 bila secret kosong. Setiap sinyal yang lolos tanda tangan disimpan di `qris_payment_signals`. Tombol "Tes koneksi" di aplikasi relay mengirim `{ gross_amount: 0, status: "probe" }`; dijawab 200 `{ probe: true }` dan tidak pernah mencocokkan pembayaran.

Ekalliptus Pay Relay 3.0 mengirim ke ERP hanya notifikasi dari DANA yang menyebut QRIS dengan satu nominal bulat ribuan (dan berumur kurang dari 5 menit); uang masuk lain tetap dikirim ke EL-Saver seperti sebelumnya, dan sisanya diabaikan. Aturannya ada di `Routing.java` di proyek relay beserta pemeriksaannya `CheckRelay.java`. Format teks notifikasi DANA ditulis dari contoh, bukan dari tangkapan notifikasi merchant sungguhan: bila pembayaran toko tidak terkonfirmasi sendiri, buka log di aplikasi relay lalu sesuaikan aturan itu.
