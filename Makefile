SERVICE  := apps/service
E2E      := e2e
COMPOSE  := docker compose -f platform/database/compose.yaml
DATABASE := $(shell command -v node >/dev/null && node $(E2E)/support/builder.ts database $(CURDIR))

MIGRATE  := cargo run -q -p database -- migration

TREE     = $(shell cp "$$(git rev-parse --git-path index)" "$$(git rev-parse --git-path tree-index)" && export GIT_INDEX_FILE="$$(git rev-parse --git-path tree-index)" && git add -A && git write-tree)
PASSED   = $(if $(ARGS),,@echo $(TREE) > "$$(git rev-parse --git-path passed-$@)")

export DATABASE_URL := postgresql://$(DATABASE_USER):$(DATABASE_PASSWORD)@localhost:$(DATABASE_PORT)/$(DATABASE)

.PHONY: dev check fmt build docker-build-service e2e e2e-deps live demo demo-init demo-reset demo-destroy live-tunnel-stop test tree docker-init docker-up docker-down docker-destroy postgres-up postgres-down database database-migration

dev: postgres-up database
	cd $(SERVICE) && topcoat dev

check:
	topcoat fmt --check --rustfmt apps platform
	cargo clippy --workspace --all-targets -- -D warnings
	cargo test --workspace
	$(PASSED)

fmt:
	topcoat fmt --rustfmt apps platform

build:
	topcoat asset bundle --package service
	cargo build -p database

e2e-deps:
	cd $(E2E) && npm ci --no-audit --no-fund && npx playwright install $(if $(CI),--with-deps )chromium

docker-build-service:
	docker build --quiet --file $(SERVICE)/Dockerfile --tag $(DATABASE)-service .

e2e: postgres-up build docker-build-service e2e-deps
	cd $(E2E) && IMAGE=$(DATABASE)-service npx playwright test --project=e2e $(ARGS)
	$(PASSED)

live: postgres-up build e2e-deps
	cd $(E2E) && MISE_ENV=live mise exec -- npx playwright test --project=live --workers=1 $(ARGS)
	$(PASSED)

demo-init demo-destroy:
	mise exec node -- node deploy/demo.ts $(@:demo-%=%)

demo: demo-init postgres-up database build e2e-deps
	cd $(E2E) && MISE_ENV=live mise exec -- node live/demo.ts

demo-reset: postgres-up
	cd $(E2E) && MISE_ENV=live mise exec -- node live/demo.ts reset
	$(COMPOSE) exec -T postgres sh -c 'dropdb --if-exists --force -U "$$POSTGRES_USER" $(DATABASE)'
	$(MAKE) database

live-tunnel-stop:
	pkill -f "cloudflared tunnel --no-autoupdate --url http://127.0.0.1:" || true
	rm -f "$$(git rev-parse --git-common-dir)/chaudiere-tunnel.json"

test: check e2e live

tree:
	@echo $(TREE)

docker-init docker-up docker-down docker-destroy:
	mise exec node -- node deploy/docker.ts $(@:docker-%=%)

postgres-up:
	$(COMPOSE) up -d --wait

postgres-down:
	$(COMPOSE) down

database: postgres-up
	$(COMPOSE) exec -T postgres sh -c 'psql -U "$$POSTGRES_USER" -d "$$POSTGRES_DB" -tAc "SELECT 1 FROM pg_database WHERE datname = '\''$(DATABASE)'\''" | grep -q 1 || createdb -U "$$POSTGRES_USER" $(DATABASE)'
	$(MIGRATE) apply

database-migration:
	$(MIGRATE) generate $(if $(NAME),--name $(NAME))
