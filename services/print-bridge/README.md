# MyEkalliptus Local Print Bridge (HP Smart Tank 583 + OpenWA)

Layanan daemon lokal di laptop/PC toko yang terhubung satu jaringan Wi-Fi dengan printer **HP Smart Tank 583** serta menjalankan listener WhatsApp pribadi (`@open-wa/wa-automate`).

## Fitur Utama
1. **OpenWA Personal Document Listener (Option B):** Menerima dokumen/gambar (`PDF`, `JPG`, `PNG`, `WEBP`, `TXT`, `MD`, `HTML`, Office) dari chat WhatsApp personal (<= 25 MB), mengabaikan grup, broadcast, stiker, voice note, audio, video, dan chat teks biasa.
2. **Approval Queue Pertama:** Setiap dokumen dari WhatsApp diunggah aman ke Neon Object Storage dan masuk status `pending_approval` di MyEkalliptus Web & Android, menunggu konfirmasi operator sebelum tercetak.
3. **Direct IPP 2.0 + PWG Raster Engine:** Merender PDF/gambar/HTML ke PWG Raster lalu mengirim langsung ke HP Smart Tank 583 via Wi-Fi (`192.168.0.5:631/ipp/print`).
4. **Mode Dry-Run Aman (`--dry-run`):** Memvalidasi PWG Raster + IPP `Validate-Job` tanpa mengeluarkan kertas atau tinta.

## Cara Setup & Pairing Pertama Kali
1. Masuk ke `https://my.ekalliptus.com/printer` menggunakan akun Owner/Staff/Finance dengan izin `printer:create`.
2. Buka tab **Perangkat & Bridge**, klik **Tambah Perangkat Bridge**, lalu salin **Agent Token** (`ekp_...`) yang hanya tampil sekali.
3. Salin template konfigurasi:
   ```powershell
   cd services\print-bridge
   Copy-Item .env.example .env
   ```
4. Isi `PRINT_AGENT_TOKEN` dan `PRINTER_HOST=192.168.0.5` di `services/print-bridge/.env` atau `.env.local` (bridge otomatis membaca `.env` dan `.env.local` pada root repo maupun folder `services/print-bridge/`, dengan prioritas lebih tinggi untuk `.env.local`).
5. Jalankan verifikasi printer tanpa kertas terlebih dahulu:
   ```powershell
   npm run verify-printer
   ```
6. Jalankan bridge mode normal (atau `npm run dry-run` untuk uji tanpa cetak fisik):
   ```powershell
   npm start
   ```
7. Saat OpenWA pertama kali aktif, pindai QR Code WhatsApp langsung di halaman web `https://my.ekalliptus.com/printer` (otomatis muncul selama bridge menyala) atau lewat log terminal memakai WhatsApp di ponsel toko. Sesi tersimpan di `.openwa-session/` agar tidak perlu scan ulang saat restart.

## Troubleshooting Pairing OpenWA
- Jika Chrome headless tidak memunculkan QR atau gagal menautkan perangkat, atur `OPENWA_HEADLESS=false` di `services/print-bridge/.env` untuk memindai QR langsung di jendela Chrome.
- Sebagai alternatif tanpa scan QR, isi `OPENWA_LINK_PHONE=628xxxxxxxxxx` (format angka saja tanpa `+`) untuk menautkan via kode 8 digit.
- Jika sesi lama rusak, hentikan bridge lalu hapus folder `.openwa-session/` (biarkan `.env` tetap ada) sebelum menjalankan ulang `npm start`.

## Perawatan Printer (Bersihkan Nozzle, dll.)

Tab **Perawatan** di Web ERP dan aplikasi Android mengirim perintah ke bridge, dan bridge
menjalankannya lewat antarmuka web resmi printer (`/cdm/report/v1/print`), sama seperti
toolbox HP. Tersedia: bersihkan nozzle tingkat 1-3, halaman verifikasi, halaman uji kualitas
cetak, penyelarasan kepala cetak, laporan status, bersihkan roda kertas, dan bersihkan noda.

### Cara mengaktifkan

1. Printer memakai sertifikat yang ditandatangani sendiri. Bridge hanya mau menghubungi
   printer bila sidik jari sertifikatnya sudah disematkan, supaya perintah tidak bisa diarahkan
   ke perangkat lain. Ambil sidik jarinya dari komputer bridge (ganti IP bila perlu):

   ```powershell
   node -e "const tls=require('node:tls'),c=require('node:crypto');const s=tls.connect({host:'192.168.0.7',port:443,rejectUnauthorized:false,servername:''},()=>{console.log(c.createHash('sha256').update(s.getPeerCertificate(true).raw).digest('hex'));s.end()});setTimeout(()=>process.exit(0),6000)"
   ```

2. Salin hasilnya ke `.env` bridge lalu jalankan ulang bridge:

   ```
   PRINTER_MAINTENANCE_CERT_SHA256=<sidik jari dari langkah 1>
   ```

3. Pastikan printer dan bridge berada di jaringan yang sama, lalu buka
   **Smart Printer > Perawatan**. Daftar tindakan hanya muncul bila printer siaga dan
   bridge sudah menyematkan sidik jari.

### Yang perlu diketahui

- Hanya Owner (dan peran yang diberi izin `printer:maintain`) yang bisa menjalankan perawatan.
- Mode dry-run tidak menjalankan perawatan.
- Penyelarasan kepala cetak mencetak satu halaman; halaman itu masih harus dipindai di
  printer untuk menyelesaikannya, jadi statusnya "Menunggu pindai".
- Bila bridge berhenti menjawab di tengah perawatan, statusnya "Tidak diketahui". Perintah
  tidak pernah diulang otomatis, karena bisa memakai tinta dua kali.
- Sertifikat printer berlaku sampai **11 November 2034**. Bila printer diganti atau
  sertifikatnya diperbarui, sidik jari di `.env` harus diganti juga.
