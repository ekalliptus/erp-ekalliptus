# Katalog Jasa Servis Laptop & Mesin Harga

Rancangan modul jasa servis laptop untuk kasir (POS) MyEkalliptus: jasa dasar (tenaga teknisi saja, tanpa sparepart) ditambah opsi tingkat kesulitan yang menyesuaikan harga secara transparan. Ditulis 15 Des 2026. Belum ada yang diterapkan ke produksi.

| Bagian | Berkas | Status |
|---|---|---|
| Skema database | `packages/db/migrations/20261215_service_pricing.sql` | lulus uji di PostgreSQL uji (`tests/database.rs`) |
| Data awal 18 layanan | `packages/db/seeds/laptop-service-catalog.json` | divalidasi tes |
| Mesin harga | `packages/contracts/src/service-pricing.ts` | 7 tes + 5 tes seed |
| API dan modal kasir | bagian 5 dan 6 dokumen ini | rancangan, belum dibangun |

## 1. Keputusan desain

- **Jasa tetap di katalog POS yang ada.** Jasa sudah menjadi `inventory_items` dengan `item_type = 'service'` sejak rilis 1.3.7, lengkap dengan harga jual dan CRUD Owner. Tabel `services` terpisah akan membuat dua katalog yang harus disinkronkan. Kolom baru ditambahkan ke `inventory_items`.
- **Setiap servis lewat work order.** Laptop yang masuk bengkel perlu dicatat (perangkat, keluhan, kelengkapan, garansi). Jasa berharga pasti langsung ditagih; jasa yang menunggu diagnosa berstatus `pending_diagnosis` sampai teknisi menetapkan harga. Saat dibayar, baris yang ditagih menjadi penjualan POS biasa, sehingga stok, keuangan, void, dan struk yang ada tetap dipakai.
- **Persentase dihitung dari jasa dasar saja (bawaan).** Rumus: `jasa = dasar + Σ fixed + Σ round(dasar × persen)`. Tiap opsi punya rupiah sendiri yang tidak bergantung opsi lain, jadi struk bisa dijumlah baris per baris dan pelanggan paham. Pilihan lain, `base_and_fixed`, ikut mengalikan biaya tetap: panggilan onsite Rp 100.000 menjadi Rp 150.000 hanya karena laptopnya MacBook, padahal pekerjaannya sama. Pilihan ini tersedia sebagai parameter, tetapi tidak dipakai.
- **Pembulatan ke rupiah penuh, setengah ke atas**, dengan aritmetika bilangan bulat (basis point), jadi hasilnya sama di Web, Android, dan server.
- **Opsi negatif boleh; harga jasa tidak pernah di bawah Rp 0.** Contoh: baterai eksternal lepas-pasang membuat jasa Rp 0. Baris Rp 0 tetap tercatat di work order dan struk, tetapi tidak disalin ke `pos_sale_items`, yang aturannya setiap baris bernilai lebih dari nol.
- **Server menghitung ulang setiap harga.** Kasir hanya mengirim id opsi dan harga yang ia lihat. Bila hitungan server berbeda (katalog berubah di tengah jalan), server menolak dengan 409 dan kasir memuat ulang katalog.
- **Salinan harga.** Nama grup, nama opsi, nominal, dan rupiah yang ditagih disalin ke `work_order_item_modifiers` saat order dibuat. Mengubah atau menghapus opsi di katalog tidak mengubah order lama (diuji).
- **Sparepart terpisah dari jasa.** Sparepart adalah produk biasa (stok berkurang saat dibayar) yang ditautkan ke baris jasanya. Bila pelanggan membawa sparepart sendiri, baris jasa ditandai `customer_supplied_part` dan tidak ada baris sparepart.
- **Poin kesulitan disimpan, belum dibayarkan.** Setiap baris menyimpan `difficulty_points` dan teknisinya, siap dipakai modul Payroll. Rumus komisi belum dibuat.

Nama di brief dan padanannya di sistem ini:

| Brief | Di sistem ini | Catatan |
|---|---|---|
| `service_categories` | `service_categories` | baru |
| `services` | `inventory_items` (`item_type = 'service'`) | ditambah `service_category_id`, `base_minutes`, `difficulty_points`, `diagnosis_required` |
| `modifier_groups`, `modifier_options`, `service_modifier_groups` | sama | baru |
| `work_orders` | `work_orders` | baru |
| `order_items` | `work_order_items`, lalu `pos_sale_items` saat dibayar | `pos_sale_items.work_order_item_id` menunjuk asalnya |
| `order_item_modifiers` | `work_order_item_modifiers` | baru |
| `item_type` `SERVICE_LABOR` / `SPAREPART` | `work_order_items.line_kind` `service_labor` / `sparepart` | nama `item_type` sudah dipakai `inventory_items` (`product` / `service`) |

## 2. ERD

```mermaid
erDiagram
  service_categories |o--o{ inventory_items : "mengelompokkan jasa"
  inventory_items ||--o{ service_modifier_groups : "jasa memakai grup"
  modifier_groups ||--o{ service_modifier_groups : "dipakai banyak jasa"
  modifier_groups ||--o{ modifier_options : "berisi opsi"
  work_orders ||--o{ work_order_items : "berisi baris"
  work_order_items |o--o{ work_order_items : "sparepart untuk jasa"
  work_order_items ||--o{ work_order_item_modifiers : "salinan opsi"
  modifier_options |o--o{ work_order_item_modifiers : "asal opsi, boleh hilang"
  inventory_items |o--o{ work_order_items : "asal katalog"
  employees |o--o{ work_orders : "teknisi dan pembuat"
  work_orders |o--o| pos_sales : "dibayar lewat"
  work_order_items |o--o{ pos_sale_items : "ditagih sebagai"
```

Aturan yang dijaga database (diuji di `tests/database.rs`):

- Opsi `fixed` tidak punya persen; opsi `percent` tidak punya nominal dan bernilai 0,01% sampai 1000%.
- Satu grup hanya punya satu opsi bawaan yang aktif. Hanya grup `multi` yang boleh punya `max_select`.
- `line_total = unit_price × qty`; tidak ada harga negatif di baris order.
- Hanya sparepart yang menunjuk baris jasa; hanya baris jasa yang boleh `customer_supplied_part`.
- Order `invoiced` wajib punya `invoiced_at`; `sale_id` hanya ada pada order `invoiced`. Order yang akhirnya gratis ditutup tanpa penjualan.
- Rentang estimasi selalu `estimate_min ≤ estimate_max`.
- Status order: `pending_diagnosis`, `in_progress`, `ready`, `invoiced`, `cancelled`.

## 3. Rumus dan contoh

```
jasa   = max(0, dasar + Σ opsi fixed + Σ round(dasar × persen))
durasi = menit dasar + Σ extra_minutes opsi
poin   = poin dasar + Σ difficulty_points opsi
```

Ganti Keyboard (dasar Rp 100.000, 60 menit, 2 poin) di MacBook, tanam baut, dengan backlight:

| Komponen | Jenis | Rupiah | Menit | Poin |
|---|---|---|---|---|
| Jasa dasar | | 100.000 | 60 | 2 |
| Tanam Baut / Bongkar Mainboard | fixed | +100.000 | +60 | +2 |
| Tambahan Backlight / RGB | fixed | +50.000 | +20 | +1 |
| MacBook | 50% dari dasar | +50.000 | +45 | +2 |
| **Jasa** | | **300.000** | **185** | **7** |

Dengan `base_and_fixed`, MacBook menjadi 50% × 250.000 = 125.000 dan jasa Rp 375.000. Kedua angka ada di tes.

Rentang harga tiap layanan dari data awal (untuk estimasi "Tunggu Diagnosa"):

| Layanan | Dasar | Rentang |
|---|---|---|
| **Hardware & Upgrade** | | |
| Mati Total | 199.000 | 199.000 sampai 1.048.500 |
| Ganti Layar | 100.000 | 100.000 sampai 550.000 |
| Ganti Keyboard | 100.000 | 100.000 sampai 575.000 |
| Port Charger | 100.000 | 100.000 sampai 450.000 |
| Ganti Baterai | 50.000 | 50.000 sampai 350.000 |
| Upgrade SSD | 50.000 | 50.000 sampai 550.000 |
| Upgrade RAM | 50.000 | 50.000 sampai 325.000 |
| Repair Engsel | 100.000 | 100.000 sampai 550.000 |
| Speaker Sember | 100.000 | 100.000 sampai 450.000 |
| **Software & Perbaikan** | | |
| Instal Windows | 50.000 | 50.000 sampai 385.000 |
| Instal Software | 25.000 | 25.000 sampai 275.000 |
| Aktivasi | 25.000 | 25.000 sampai 250.000 |
| BlueScreen | 75.000 | 75.000 sampai 375.000 |
| BlackScreen | 100.000 | 100.000 sampai 450.000 |
| No Display | 150.000 | 150.000 sampai 875.000 |
| Layar Blank | 150.000 | 150.000 sampai 575.000 |
| Keyboard Error | 50.000 | 50.000 sampai 375.000 |
| Wifi Error | 25.000 | 25.000 sampai 287.500 |

Nama, bagian, dan harga dasar mengikuti daftar harga resmi toko ("Daftar Harga Servis Laptop": harga mulai dari, jasa teknisi saja, belum termasuk sparepart), dan tes seed mencocokkannya baris demi baris. Karena harga itu "mulai dari", tidak ada pilihan opsi bawaan yang membuat jasa lebih murah dari harga dasarnya. Nominal opsi (tingkat kesulitan, tipe perangkat, kecepatan, lokasi) tidak ada di daftar itu dan masih perkiraan; Owner mengubahnya lewat editor opsi.

## 4. Data awal

`packages/db/seeds/laptop-service-catalog.json` memuat 2 kategori, 24 grup opsi, dan 18 layanan. Grup global (`device_tier`, `sla`, `location`, `data_backup`) dipakai ulang oleh banyak layanan; grup lain khusus satu layanan. Kode grup dan opsi stabil, jadi penerapan ke database bisa `INSERT ... ON CONFLICT (code) DO UPDATE` tanpa menggandakan. Tes seed menjaga:

- 18 layanan dengan SKU dan nama unik;
- setiap rujukan kategori dan grup ada;
- grup `single` wajib punya tepat satu bawaan; grup lain tidak punya bawaan;
- nominal dalam kelipatan Rp 1.000, persen dalam basis point bulat;
- setiap layanan dengan pilihan bawaan berharga tepat jasa dasarnya, dan semua kombinasi berada di antara Rp 0 dan Rp 2.000.000.

## 5. API

Semua nominal uang dikirim sebagai string, sama seperti katalog yang ada (`"sell_price": "52500"`). Klien mengubahnya ke number sebelum memanggil `priceService`. Izin mengikuti kasir sekarang: baca katalog `finance:view`, membuat dan menagih order `finance:create`.

### GET `/api/finance/pos/catalog`

Respons yang ada ditambah `service_pricing`. Grup dan opsi disertakan per layanan (sudah urut tampilan, hanya yang aktif), supaya klien tidak perlu menyusunnya sendiri.

```json
{
  "warehouses": [],
  "accounts": [],
  "products": [],
  "service_pricing": {
    "percent_basis": "base",
    "categories": [{ "id": "3c1e...", "code": "hardware", "name": "Hardware & Upgrade" }],
    "services": [
      {
        "id": "6f1c...",
        "sku": "SVC-GANTI-KEYBOARD",
        "name": "Ganti Keyboard",
        "category_code": "hardware",
        "base_price": "100000",
        "base_minutes": 60,
        "difficulty_points": 2,
        "diagnosis_required": false,
        "modifier_groups": [
          {
            "id": "a01d...",
            "name": "Tipe Pemasangan Keyboard",
            "selection": "single",
            "required": true,
            "max_select": null,
            "options": [
              { "id": "b11a...", "name": "Non-Tanam / Klip", "adjustment_type": "fixed", "amount": "0", "percent_bp": 0, "extra_minutes": 0, "difficulty_points": 0, "is_default": true },
              { "id": "b11b...", "name": "Tanam Baut / Bongkar Mainboard", "adjustment_type": "fixed", "amount": "100000", "percent_bp": 0, "extra_minutes": 60, "difficulty_points": 2, "is_default": false }
            ]
          }
        ]
      }
    ]
  }
}
```

### POST `/api/finance/pos/work-orders`

Membuka order. Dengan `checkout`, order langsung ditagih (jasa berharga pasti, pelanggan menunggu). Tanpa `checkout`, order tersimpan dan menunggu.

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
  "lines": [
    {
      "service_id": "6f1c...",
      "option_ids": ["b11b...", "c22a...", "d33d..."],
      "expected_unit_price": 300000,
      "customer_supplied_part": false,
      "technician_note": "Tombol A, S, D mati",
      "parts": [{ "inventory_item_id": "e44e...", "qty": 1, "expected_unit_price": 185000 }]
    }
  ],
  "checkout": { "payment_method": "cash", "paid_amount": 500000, "warehouse_id": "f55f..." }
}
```

- `status`: `in_progress` untuk harga pasti, `pending_diagnosis` untuk tunggu diagnosa. Order `pending_diagnosis` tidak boleh membawa `checkout`.
- Server memvalidasi `option_ids` dengan aturan yang sama dengan `priceService`, menghitung harga, dan menolak 409 bila berbeda dari `expected_unit_price`.
- Untuk `pending_diagnosis`, server menyimpan pilihan awal dan rentang estimasi gabungan (`estimate_min`, `estimate_max`) dari `servicePriceRange`.
- `request_id` yang sama dengan isi sama mengembalikan order yang sama (200); isi berbeda ditolak 409.
- Seluruh order, baris, salinan opsi, audit log, dan (bila ada `checkout`) penjualan POS ditulis dalam satu transaksi.

Respons `201`:

```json
{
  "work_order": {
    "id": "0a1b...",
    "wo_number": "WO-20261215-0007",
    "status": "invoiced",
    "estimate_min": "485000",
    "estimate_max": "485000",
    "total_amount": "485000",
    "items": [
      {
        "id": "1c2d...",
        "line_kind": "service_labor",
        "item_name": "Ganti Keyboard",
        "base_price": "100000",
        "unit_price": "300000",
        "minutes": 185,
        "difficulty_points": 7,
        "customer_supplied_part": false,
        "modifiers": [
          { "group_name": "Tipe Pemasangan Keyboard", "option_name": "Tanam Baut / Bongkar Mainboard", "adjustment_type": "fixed", "price_delta": "100000" },
          { "group_name": "Tambahan Keyboard", "option_name": "Tambahan Backlight / RGB", "adjustment_type": "fixed", "price_delta": "50000" },
          { "group_name": "Kelas Perangkat", "option_name": "MacBook", "adjustment_type": "percent", "percent_bp": 5000, "price_delta": "50000" }
        ]
      },
      { "id": "2d3e...", "line_kind": "sparepart", "labor_item_id": "1c2d...", "item_name": "Keyboard Asus X441", "unit_price": "185000" }
    ]
  },
  "sale": { "id": "3e4f...", "sale_number": "POS-20261215-0031", "change_amount": "15000" }
}
```

Galat: `400` dengan `fieldErrors` (input tidak valid, opsi wajib kosong, opsi tidak dikenal) dan `409` (harga berubah, atau `request_id` dipakai ulang dengan isi berbeda).

### Endpoint work order lainnya

| Endpoint | Fungsi |
|---|---|
| `GET /api/finance/pos/work-orders?status=pending_diagnosis&limit=30&offset=0` | daftar order, terbaru dulu |
| `GET /api/finance/pos/work-orders/{id}` | detail lengkap dengan salinan opsi |
| `PUT /api/finance/pos/work-orders/{id}/lines` | teknisi mengganti baris setelah diagnosa; body `lines` seperti di atas; hanya untuk `pending_diagnosis` dan `in_progress` |
| `POST /api/finance/pos/work-orders/{id}/status` | `{ "status": "in_progress" \| "ready" \| "cancelled", "cancel_reason": "..." }` |
| `POST /api/finance/pos/work-orders/{id}/invoice` | `{ "payment_method", "paid_amount", "warehouse_id", "expected_total" }`; membuat penjualan POS dari baris bernilai lebih dari nol; 409 bila `expected_total` berbeda |

Endpoint Owner untuk mengelola grup dan opsi (`/api/finance/pos/modifier-groups`) dibuat setelah alur kasir jalan; sampai itu data awal cukup.

## 6. Modal kasir

Alur: ketuk kartu jasa, modal terbuka dengan pilihan bawaan sudah tercentang, ubah opsi bila perlu, ketuk **Tambah**. Dua ketukan bila bawaannya sudah benar, tiga bila ada opsi yang diubah.

### Web (Vue)

```
PosRegister.vue
├─ ServiceTile                     kartu jasa: nama, "mulai Rp 100.000", lencana "Diagnosa" bila diagnosis_required
└─ ServiceOptionsDialog.vue        modal; state = Set<optionId> dari defaultOptionIds(service)
   ├─ Header                       nama jasa, jasa dasar, tombol tutup (Esc)
   ├─ ModifierGroupField × n       single: role="radiogroup"; multi: role="group" + checkbox
   │  └─ OptionChip                label + lencana harga: "+Rp 50.000", "+20%", "Gratis", "-Rp 50.000"; tinggi ≥ 48 px
   ├─ PartSection                  saklar "Sparepart dari customer" atau tombol "Tambah sparepart" (cari produk)
   ├─ TechnicianNote               textarea opsional, maks 500 karakter
   └─ Footer (tetap di bawah)      rincian opsi yang mengubah harga, total live, estimasi "± 3 j 5 m",
                                   [Tunggu Diagnosa]  [Tambah Rp 300.000]
```

- Harga dihitung ulang setiap ketukan dengan `priceService`; tombol **Tambah** mati dan pesan galatnya tampil bila pilihan belum valid (misalnya grup wajib kosong).
- Grup `single` mengganti pilihan; grup `multi` menyalakan dan mematikan; opsi tersisa nonaktif bila `max_select` tercapai.
- Lencana persen menampilkan rupiahnya juga ("+50% · Rp 50.000"), supaya kasir tahu dampaknya.
- **Tunggu Diagnosa** membuka formulir penerimaan (nama, nomor, perangkat, keluhan, kelengkapan) dan menampilkan rentang `servicePriceRange` sebagai estimasi untuk pelanggan.
- Baris jasa di keranjang menampilkan nama, ringkasan opsi bernilai, dan harga; mengetuknya membuka modal yang sama dengan pilihan sebelumnya.

### Android (Flutter)

```
PosRegisterScreen
└─ ServiceOptionsSheet             showModalBottomSheet(isScrollControlled), menutupi dock
   ├─ ChoiceChip (single) / FilterChip (multi), tinggi ≥ 48 dp
   ├─ catatan teknisi + sparepart
   └─ footer tetap di atas keyboard: total live, estimasi, [Tunggu Diagnosa] [Tambah]
```

Logika harga Android memakai salinan Dart dari `service-pricing.ts`. Salinan itu dan versi Rust di server diuji dengan kasus yang sama dengan `service-pricing.test.ts`, seperti aturan tipe akun pembayaran.

### Struk

Hanya opsi yang mengubah harga yang dicetak; pilihan Rp 0 (Laptop Standar, Reguler, Di Workshop) dilewati.

```
WO-20261215-0007                 15/12/2026 10:42
Asus VivoBook X441 (K8N0CV123)
-------------------------------------------------
Ganti Keyboard                         Rp 300.000
  Jasa dasar                           Rp 100.000
  Tanam Baut / Bongkar Mainboard      +Rp 100.000
  Tambahan Backlight / RGB             +Rp 50.000
  MacBook (+50% jasa dasar)            +Rp 50.000
  Estimasi pengerjaan 3 jam 5 menit
Keyboard Asus X441 (sparepart)         Rp 185.000
-------------------------------------------------
TOTAL                                  Rp 485.000
```

## 7. Urutan pembangunan

1. Terapkan migrasi dan data awal ke database VPS (butuh izin pemilik).
2. Rust: perluas katalog, endpoint work order, port mesin harga dengan kasus uji yang sama.
3. Web: modal opsi, keranjang, formulir penerimaan, daftar work order.
4. Android: hal yang sama, diperiksa dengan `FloatingNavShell` sungguhan di 360x640 dan 412x915.
5. Struk PDF dengan rincian opsi.
6. CRUD Owner untuk grup dan opsi.

Belum dirancang: rumus komisi teknisi dari poin kesulitan, garansi servis (masa dan klaim), dan biaya cek bila pelanggan batal setelah diagnosa.
