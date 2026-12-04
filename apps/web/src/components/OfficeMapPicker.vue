<script setup lang="ts">
import 'leaflet/dist/leaflet.css';
import L from 'leaflet';
import { onMounted, onUnmounted, ref, watch } from 'vue';

const props = withDefaults(
  defineProps<{
    latitude: number;
    longitude: number;
    radiusMeters: number;
    heightClassName?: string;
  }>(),
  {
    heightClassName: 'h-64',
  },
);

const emit = defineEmits<{
  pick: [lat: number, lng: number];
}>();

const PIN_ICON = L.divIcon({
  className: 'ekalliptus-office-pin',
  html: '<div style="width:20px;height:20px;border-radius:9999px;background:#0F766E;border:3px solid #FFFFFF;box-shadow:0 2px 8px rgba(0,0,0,0.35);"></div>',
  iconSize: [20, 20],
  iconAnchor: [10, 10],
});

const containerRef = ref<HTMLDivElement | null>(null);
let map: L.Map | null = null;
let marker: L.Marker | null = null;
let circle: L.Circle | null = null;
let invalidateTimer: number | null = null;

onMounted(() => {
  const el = containerRef.value;
  if (!el || map) return;

  map = L.map(el, {
    center: [props.latitude, props.longitude],
    zoom: 16,
  });

  L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
    attribution: '&copy; OpenStreetMap contributors',
    maxZoom: 19,
  }).addTo(map);

  marker = L.marker([props.latitude, props.longitude], {
    icon: PIN_ICON,
    draggable: true,
  }).addTo(map);

  circle = L.circle([props.latitude, props.longitude], {
    radius: props.radiusMeters,
    color: '#0F766E',
    fillColor: '#14B8A6',
    fillOpacity: 0.16,
    weight: 2,
  }).addTo(map);

  marker.on('dragend', () => {
    if (!marker) return;
    const pos = marker.getLatLng();
    emit('pick', Number(pos.lat.toFixed(6)), Number(pos.lng.toFixed(6)));
  });

  map.on('click', (e: L.LeafletMouseEvent) => {
    emit('pick', Number(e.latlng.lat.toFixed(6)), Number(e.latlng.lng.toFixed(6)));
  });

  invalidateTimer = window.setTimeout(() => {
    map?.invalidateSize();
  }, 160);
});

watch(
  () => [props.latitude, props.longitude, props.radiusMeters] as const,
  ([lat, lng, radius]) => {
    if (!map || !marker || !circle) return;

    const nextLatLng = L.latLng(lat, lng);
    const prevLatLng = marker.getLatLng();
    marker.setLatLng(nextLatLng);
    circle.setLatLng(nextLatLng);
    circle.setRadius(radius);

    if (prevLatLng.distanceTo(nextLatLng) > 50) {
      map.setView(nextLatLng, map.getZoom(), { animate: true });
    }
  },
);

onUnmounted(() => {
  if (invalidateTimer !== null) {
    window.clearTimeout(invalidateTimer);
    invalidateTimer = null;
  }
  if (map) {
    map.remove();
    map = null;
  }
  marker = null;
  circle = null;
});
</script>

<template>
  <div class="space-y-1.5">
    <div
      ref="containerRef"
      :class="`${heightClassName} w-full overflow-hidden rounded-lg border border-border-strong z-0`"
      aria-label="Peta pilih koordinat kantor"
    />
    <p class="text-[11px] text-text-secondary">
      Ketuk peta atau geser pin untuk menentukan titik pusat kantor &amp; lingkaran radius.
    </p>
  </div>
</template>
