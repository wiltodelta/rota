## 2026-12-01T21:18:00Z - подмена версии CLI на unreported под конкурентной нагрузкой

applied: github-releases-auth-resolved helped - codex-release получен штатным авторизованным запросом со статусом 200 без ручного обхода через gh api.
id: installed-version-timeout-unreported
cue: `scripts/check-harnesses.sh` завершается с кодом 0, но в `collection.json` у одной из записей `installed-*` поле `version` равно `"unreported"`.
lesson: Проверить поле `version` у всех четырёх записей `installed-*` в `collection.json` до вызова `accept`; если там оказалось `"unreported"`, убедиться, что сам CLI отдаёт `--version` штатно, дождаться завершения конкурирующих сборок `cargo`/`maintain` в соседних рабочих деревьях и повторить `scripts/check-harnesses.sh` и `collect --contracts-ok`, иначе `progress.json` перезапишет реальную версию строкой `"unreported"` и зафиксирует искажённый SHA-256 каталога.
evidence: При параллельном выполнении `cargo test` в соседнем рабочем дереве (`load average: 50.04`) тест `installed_model_metadata_without_generation` прошёл за `64.95s` с кодом `0`, однако 5-секундный вызов `ExecutableDiscovery::version` для `agy` истёк и записал `"version": "unreported"` в `catalog.json`; прямой вызов `agy --version` вернул актуальную версию за `1.54s`, а повторный прогон после завершения конкурирующего `cargo test` зафиксировал реальную версию и стабильный SHA-256 `installed-antigravity`.
confidence: high, подмена версии и SHA-256 изолирована выходом за 5-секундный таймаут `ExecutableDiscovery::version` и устранена повторным прогоном без изменений кода.
needs: code crates/rota-core/tests/installed_harness_contracts.rs - увеличить таймаут чтения версии CLI при экспорте ROTA_HARNESS_REVIEW_OUTPUT или не маскировать таймаут значением "unreported".

## 2026-11-29T23:35:00Z - таймаут AntigravityCatalog под высокой параллельной нагрузкой

applied: github-releases-auth-resolved helped - codex-release получен штатным авторизованным запросом со статусом 200 без ручного обхода через gh api.
id: antigravity-catalog-contention-deadline
cue: `scripts/check-harnesses.sh` падает на `installed_model_metadata_without_generation` с `Some Antigravity model families could not be verified` после выполнения свыше 75 секунд.
lesson: Проверить текущую нагрузку хоста (`uptime`) и параллельные процессы агентов, прежде чем считать сбой регрессией каталога или оставлять `installed-*` в `unavailable`; при высокой конкурентной нагрузке дождаться её спада и повторить `scripts/check-harnesses.sh` и `collect --contracts-ok`, так как `AntigravityCatalog::read_result` запускает `2 + 2*N` отдельных процессов `agy` внутри жёсткого лимита 75 с.
evidence: При `load averages: 125.11 154.11 156.68` первый запуск `installed_model_metadata_without_generation` завершился за `88.62s` с паникой `Some Antigravity model families could not be verified` (одиночный вызов `agy -p /model` занимал до `26.72s`), тогда как после снижения `load average` до `11.56` повторный прогон `scripts/check-harnesses.sh` завершился за `41.04s` с кодом `0` и подтвердил все 11 семейств `agy 1.5.20`.
confidence: high, задержка изолирована таймингом одиночных вызовов `agy -p /model` под конкурентной нагрузкой и подтверждена чистым повторным прогоном без изменений кода.

## 2026-11-22T19:10:00Z - авторизованное чтение GitHub API в harness_review.py

id: github-releases-auth-resolved
cue: `harness_review.py collect` запрашивает `codex-release` (`api.github.com/repos/openai/codex/releases/latest`).
lesson: Не требуется ручной обход через `gh api` при штатном сборе: `scripts/harness_review.py` сам передаёт токен GitHub и получает ответ 200; возвращаться к ручной проверке только если авторизованный запрос вернёт ошибку.
evidence: При сборе `2026-11-22T19:07Z` запрос `GET https://api.github.com/repos/openai/codex/releases/latest` прошёл с `authenticated=True` и `status=200`, а тест `test_github_api_source_is_read_with_the_token_and_never_logs_it` в `scripts/tests/test_harness_review.py` подтверждён.
confidence: high, подтверждено тестом и успешным живым сбором.
supersedes: github-releases-unauth-403

## 2026-11-15T19:18:00Z - лимит GitHub API у codex-release

id: github-releases-unauth-403
cue: `harness_review.py collect` помечает `codex-release` (`api.github.com/repos/openai/codex/releases/latest`) как `unavailable` с `HTTPError` 403.
lesson: Оставить `codex-release` вне `accept --reviewed`, чтобы `progress.json` сохранил честный статус `unavailable` и счётчик `failures`, но прочитать `gh api repos/openai/codex/releases/latest` в режиме чтения для проверки протокольных изменений текущего выпуска в самом обзоре.
evidence: При сборе `2026-11-15T19:08Z` неавторизованный `urlopen` получил HTTP 403 rate limit от `api.github.com`, тогда как `gh api repos/openai/codex/releases/latest` вернул карточку актуального выпуска `rust-v0.169.0`.
confidence: low, первое наблюдение лимита на этом источнике.
needs: code scripts/harness_review.py - использовать авторизованный GitHub-клиент или токен окружения при чтении `api.github.com/repos/*/releases/latest`.

## 2026-11-01, America/Los_Angeles - область поиска ACP

cue: Запрос Context7 явно называет ACP v1, но результаты ссылаются на `/protocol/v2/` и `/rfds/`.
lesson: Проверять версию в URL каждого результата и читать опубликованный v1 напрямую до оценки изменения адаптера. Указание v1 в запросе не ограничивает выдачу этой версией.
evidence: Запрос о resource links и permission cancellation вернул v2 schema/content и RFD subagents; соответствующий v1 прочитан по https://agentclientprotocol.com/protocol/v1/tool-calls и https://agentclientprotocol.com/protocol/v1/content.
confidence: low, одно наблюдение для явно версионного запроса; предыдущий обзор отдельно отмечал смешивание с RFD.

## 2026-10-31T01:10:00Z - первый обзор

cue: Context7 возвращает совпадения ACP из `docs/rfds/` рядом с действующим протоколом.
lesson: Сверять вывод с опубликованным ACP v1, а RFD считать проектом, пока нативный контракт используемого агента не подтвердит соответствующую возможность.
evidence: Запрос о tool content и permission cancellation вернул RFD subagents/request-cancellation/mcp-over-acp; опубликованные контракты находятся на https://agentclientprotocol.com/protocol/v1/tool-calls и https://agentclientprotocol.com/protocol/v1/content.
confidence: low, одно наблюдение выдачи Context7; различие расположений документов проверено непосредственно.
