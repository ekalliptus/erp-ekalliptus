FROM node:22-alpine AS builder
WORKDIR /app

COPY package.json package-lock.json ./
COPY packages/contracts/package.json ./packages/contracts/
COPY packages/db/package.json ./packages/db/
COPY functions/erpapi/package.json ./functions/erpapi/

RUN npm ci --workspace=packages/contracts --workspace=packages/db --workspace=functions/erpapi --include-workspace-root

COPY packages/contracts ./packages/contracts
COPY packages/db ./packages/db
COPY functions/erpapi ./functions/erpapi

RUN npm run build:api:bundle

FROM node:22-alpine AS runner
WORKDIR /app
ENV NODE_ENV=production

COPY package.json package-lock.json ./
COPY packages/contracts/package.json ./packages/contracts/
COPY packages/db/package.json ./packages/db/
COPY functions/erpapi/package.json ./functions/erpapi/

RUN npm ci --omit=dev --workspace=functions/erpapi --workspace=packages/db --workspace=packages/contracts

COPY --from=builder /app/functions/erpapi/dist ./functions/erpapi/dist

EXPOSE 4100
USER node
CMD ["node", "functions/erpapi/dist/server.mjs"]
