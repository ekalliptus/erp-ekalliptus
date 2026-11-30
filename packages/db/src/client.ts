import { drizzle as drizzleNodePg } from 'drizzle-orm/node-postgres';
import { Pool as PgPool } from 'pg';
import * as schema from './schema.js';

function normalizePgConnectionString(connectionString: string): string {
  return connectionString.includes('sslmode=require')
    ? connectionString.replace('sslmode=require', 'sslmode=verify-full')
    : connectionString;
}

export function createFunctionDb(connectionString: string) {
  const pool = new PgPool({
    connectionString: normalizePgConnectionString(connectionString),
    max: 5,
    idleTimeoutMillis: 30_000,
    connectionTimeoutMillis: 10_000,
  });
  return {
    pool,
    db: drizzleNodePg(pool, { schema }),
  };
}

export function createDirectDb(connectionString: string) {
  const pool = new PgPool({
    connectionString: normalizePgConnectionString(connectionString),
    max: 2,
    idleTimeoutMillis: 30_000,
    connectionTimeoutMillis: 10_000,
  });
  return {
    pool,
    db: drizzleNodePg(pool, { schema }),
  };
}

export function createServerlessDb(connectionString: string) {
  return createDirectDb(connectionString);
}

export type FunctionDb = ReturnType<typeof createFunctionDb>['db'];
export type ServerlessDb = FunctionDb;
