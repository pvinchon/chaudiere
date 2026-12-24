ALTER TABLE "comments" ADD COLUMN "stored_at" TIMESTAMPTZ(6);
UPDATE "comments" SET "stored_at" = "created_at";
ALTER TABLE "comments" ALTER COLUMN "stored_at" SET NOT NULL;
CREATE TABLE "repos" (
    "name" TEXT NOT NULL,
    "synced_from" TIMESTAMPTZ(6),
    "synced_at" TIMESTAMPTZ(6),
    "catch_up" BOOLEAN NOT NULL,
    "resync" BOOLEAN NOT NULL,
    "error" TEXT,
    "lease_owner" TEXT,
    "lease_until" TIMESTAMPTZ(6),
    PRIMARY KEY ("name")
);
