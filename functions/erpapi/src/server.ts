import { existsSync } from 'node:fs';
import { serve } from '@hono/node-server';
import { config as loadDotenv } from 'dotenv';
import { getPool } from './db.js';
import app from './index.js';
import { closeRealtimeHub } from './services/realtime.js';

if (existsSync('.env.local')) {
  loadDotenv({ path: '.env.local' });
}
if (existsSync('.env')) {
  loadDotenv({ path: '.env' });
}

const host = process.env.HOST || '0.0.0.0';
const port = Number.parseInt(process.env.PORT || '4100', 10) || 4100;

const server = serve(
  {
    fetch: app.fetch,
    hostname: host,
    port,
  },
  (info) => {
    console.log(`[erpapi] listening on http://${host}:${info.port}`);
  },
);

let shuttingDown = false;
async function shutdown(signal: string) {
  if (shuttingDown) return;
  shuttingDown = true;
  console.log(`[erpapi] shutting down on ${signal}`);
  server.close();
  await closeRealtimeHub().catch(() => {});
  await getPool().end().catch(() => {});
  process.exit(0);
}

process.on('SIGINT', () => void shutdown('SIGINT'));
process.on('SIGTERM', () => void shutdown('SIGTERM'));
