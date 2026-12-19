CREATE TYPE "thread_kind" AS ENUM ('issue', 'pull_request');
CREATE TABLE "comments" (
    "id" TEXT NOT NULL,
    "thread_id" TEXT NOT NULL,
    "author" TEXT NOT NULL,
    "body" TEXT NOT NULL,
    "url" TEXT NOT NULL,
    "created_at" TIMESTAMPTZ(6) NOT NULL,
    PRIMARY KEY ("id")
);
CREATE INDEX "index_comments_by_thread_id" ON "comments" ("thread_id");
CREATE TABLE "threads" (
    "id" TEXT NOT NULL,
    "repo" TEXT NOT NULL,
    "number" BIGINT NOT NULL,
    "kind" "thread_kind" NOT NULL,
    "title" TEXT NOT NULL,
    "open" BOOLEAN NOT NULL,
    "author" TEXT NOT NULL,
    "url" TEXT NOT NULL,
    "updated_at" TIMESTAMPTZ(6) NOT NULL,
    PRIMARY KEY ("id")
);
CREATE TABLE "events" (
    "delivery_id" TEXT NOT NULL,
    "kind" TEXT NOT NULL,
    "received_at" TIMESTAMPTZ(6) NOT NULL,
    PRIMARY KEY ("delivery_id")
);
