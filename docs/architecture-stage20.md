# V2-20 — escritas da GPU em memória write-combined ficam na GPU (porte do fork AMD)

Base: `perf/v2-19-handoff` (`9fdda50`). Branch: `perf/wc-no-back`.
Nada foi compilado nem executado aqui: o ambiente WSL não tem MSVC.
Checado só com `rustfmt --check`.

## Fork estudado

`eikkapine/victory-amd`, renomeado para "jaxe", release `v2026.12.01.1`,
GPL-3.0. O repositório tem um único commit squashed (`a60ac13`); a release
`v2026.11.30.8` citada no README não existe mais como tag. Os zips de
comparação citados (`VIctory-comparacao-completa.zip` etc.) não estão no
repositório nem neste ambiente; os números do fork não foram verificados.

### Diferenças relevantes encontradas

| Mecanismo (fork) | Arquivo / função | Existe aqui? | Efeito esperado | Risco |
|---|---|---|---|---|
| `JAXE_WC_NO_BACK` + `JAXE_WC_KEEP_STORES` (ligados no launcher do fork) | `wc.rs` (`skip_back`, `Ranges`, `kind`), `Shadow::card_owns`, `Shadow::update`, `HostList::defer_gpu_write`, declaração de picked em `Host::submit` | **Não** (portado neste commit) | Escritas de shaders em memória que o título pediu como write-combined (bit 0x400) deixam de ter snapshot, comparação e copy-back | Correto só se a CPU do título não lê essa memória de volta (o console não lê memória WC) |
| `JAXE_CARD_BUFFERS_MIN_MB=1` | `shadow::card_limits` | Sim (perfil V2-18 GPU comparisons) | Mais cópias na VRAM, comparação na GPU em vez de snapshot na CPU; pré-requisito do WC no-back (`skip_back` exige cópia na VRAM) | VRAM disputada com texturas |
| Renderer port #1 `JAXE_PORT_CONSTANTS` / `JAXE_PORT_ALL` | `port.rs` | Parcial (`VICTORY_SECTION_PORT`, V2) | Heap gráfico de 32 bits do título (185 MB, inclui o buffer de 174 MB) aberto in-place por uma vista nossa (`OpenExistingHeapFromAddress1`): sem cópia, sem refresh, sem copy-back | Comparar com `section_port.rs` antes de portar |
| `JAXE_PORT_JOURNAL`, `JAXE_PORT_GUARD`, `JAXE_PORT_DESCRIPTORS`, `JAXE_PORT_CBV` | `port_journal.rs`, `port_descriptors.rs`, `port_cbv.rs` | Não | Menos espera da thread de submissão pelos registros de heaps e pelo lock do journal | A medir |
| `JAXE_TEXTURE_MAX` (padrão 1024, cai para 512/256 perto do limite de VRAM) | `resource.rs` `over_cap` | Não | Pula os maiores mips de texturas | **Reduz qualidade gráfica**: viola a restrição do projeto. Números do fork não são comparáveis em qualidade |
| FSR 4K, frame generation, `Locked 30 + Frame Gen` | launcher | Não | — | Fora das restrições do projeto |

Leitura: o ganho de snapshots do fork (2,3 MB/frame contra ~235 MB aqui,
segundo o histórico) é coerente com WC no-back + cópias de 1 MiB na VRAM.
Este título pede como write-combined `0x2404` (1.790 MB e 1.277 MB) e
`0x42404` (linhas `title memory asked for as protection` dos logs de 01/12).

## O que foi portado

`crates/victory-gpu/src/wc.rs` (do `wc.rs` do fork, prefixo `JAXE_` trocado
por `VICTORY_`, sem os contadores copied-up/back por tipo):

- `title_memory_protection` registra o tipo (cached / write-combined /
  uncached) de cada faixa pedida pelo título. Chamado por
  `victory_gpu::title_memory_protection`, que o xmem já chama.
- `skip_back(address, len, carded, watched)`: verdadeiro só se a faixa toda
  é write-combined, tem pelo menos `VICTORY_WC_NO_BACK_MIN_KB` (64 KiB), a
  cópia está na VRAM e a memória é write-watched (kernel ou guardas).
  Faixas pequenas continuam com copy-back (leituras da CPU que o título faz,
  como resultados de culling, são pequenas).

Integração:

- `HostList::defer_gpu_write` e a declaração de views picked em
  `Host::submit`: faixas com `skip_back` não são declaradas (sem snapshot,
  comparação, copy-back nem espera); viram `Shadow::card_owns`.
- `Shadow::card_owns`: guarda a faixa em `card_owned`; com
  `VICTORY_WC_KEEP_STORES=1`, a cópia na VRAM passa a subir só os dwords que
  a CPU mudou (mecanismo `changes_only` que já existia).
- `Shadow::update`: se a memória não é write-watched, as faixas em
  `card_owned` ficam de fora do refresh, para não sobrescrever o que a GPU
  escreveu com bytes velhos da memória do título.
- Linha de log por segundo: `shaders' writes into write-combined title
  memory left on the card`.

Os três switches começam desligados no código.

## Invariantes

1. A CPU do título não lê de volta memória que pediu como write-combined.
   Se ler, verá bytes antigos. O fork tem um census (`JAXE_WC_CENSUS`) que
   conta leituras da CPU nessas páginas; não foi portado.
2. Só cópias na VRAM e memória write-watched entram no caminho novo.
   Escritas da CPU continuam subindo pelo write-watch.
3. Nada muda em declarações fora de memória write-combined.

## Como testar

Compilar:

```powershell
cargo +1.98.1 build --profile diag --locked -p victory --features diagnostics
powershell.exe -ExecutionPolicy Bypass -File ".\scripts\VIctory-Launcher-structural.ps1"
```

No launcher, perfil `V2-20 - combined + WC no-back (test)` (o novo
padrão). Ele é o `V2-18 - combined` mais `VICTORY_WC_NO_BACK=1`,
`VICTORY_WC_KEEP_STORES=1` e `VICTORY_WC_STATS=1`. Controle: `V2-18 -
combined (test)`, mesma sequência de gameplay, menu excluído.

Comparar:
- `shaders' writes into write-combined title memory left on the card`
  (MB declarados que deixaram de voltar);
- snapshots por frame (`shader writes looked for on the CPU`);
- copy-back / landing e `ranges done with`;
- preparação, FPS, frametime;
- **integridade visual**: personagens, vegetação, partículas, sombras e
  qualquer coisa que dependa de compute (skinning, culling). Uma leitura da
  CPU de memória WC que este porte quebrou aparece como objeto sumindo,
  piscando ou travado.

Se houver artefato: rodar de novo com `VICTORY_WC_NO_BACK_MIN_KB=1024`
(menos faixas na GPU) para isolar.
