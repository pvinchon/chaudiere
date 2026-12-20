ALTER TABLE "tasks" ADD COLUMN "lease_until" TIMESTAMPTZ(6);
ALTER TABLE "tasks" ADD COLUMN "lease_owner" TEXT;
CREATE INDEX "index_tasks_by_lease_owner" ON "tasks" ("lease_owner");
CREATE TABLE "instances" (
    "id" TEXT NOT NULL,
    "workers" BIGINT NOT NULL,
    "seen_at" TIMESTAMPTZ(6) NOT NULL,
    PRIMARY KEY ("id")
);
