# V2-20 (02/12/2026) — branch `perf/wc-no-back`

Sobre `perf/v2-19-handoff`. Porte do `JAXE_WC_NO_BACK`/`JAXE_WC_KEEP_STORES`
do fork eikkapine/victory-amd: escritas de shaders em memória que o título
pediu como write-combined ficam na GPU (sem snapshot nem copy-back). Não
compilado. Detalhes, tabela de diferenças com o fork e como testar:
`docs/architecture-stage20.md`. Perfil do launcher: `V2-20 - combined + WC
no-back (test)`; controle: `V2-18 - combined (test)`.

Atenção: o fork limita texturas (`JAXE_TEXTURE_MAX`, padrão 1024) e usa
FSR/frame generation no launcher. Seus números de FPS não são comparáveis
em qualidade com os deste projeto.

---

# Continuidade do projeto — V2-19 (01/12/2026)

**Leia esta seção antes do histórico.** Meta: gameplay real a 30 FPS estáveis na RX 6600 XT (8 GB), Ryzen 5 5500, 16 GB RAM, Windows 11, sem tela preta, draws omitidos ou crashes. Melhorar o VIctory, não adaptar o computador aos problemas dele. Não prometer 30 FPS sem benchmark.

## Estado do código e validação

- Base original local: `a5b5b2c151193bf8131b44cae28bb6e8bae3eaa3`; `14eb5a7` na branch `perf/list-reuse-fix` acrescentou somente `docs/architecture-redesign.md`.
- V2-07–12 compilou em Windows (release: 40,14 s, 15 warnings); V2-13–18 foi executado em dois perfis. V2-19 é experimental: aplicação validada sobre a base reconstruída, mas NÃO compilado nem executado. Não confundir código local, código remoto e resultados de testes. Verificar SHA e `git status` antes de alterar.
- V2-19 usa heap para snapshots pequenos (até 64 KiB, orçamento de 64 MiB). Os mecanismos de coerência, descritores, renderer, retirement e shared backing de V2 não foram todos validados como caminho de produção.
- Documentos `docs/architecture-stage*.md` registram as decisões implementadas. Manter `scripts/VIctory-Launcher-structural.ps1` funcional.

## PRIORIDADE ZERO — estudar o fork que rodou em hardware semelhante

O usuário pede expressamente que a próxima IA explore **[eikkapine/victory-amd](https://github.com/eikkapine/victory-amd)**, sobretudo a [release v2026.11.30.8](https://github.com/eikkapine/victory-amd/releases/tag/v2026.11.30.8). O relato menciona Ryzen 5 5500, RX 6600 e 32 GB RAM; nossa máquina-alvo tem RX 6600 XT e 16 GB, portanto não são idênticas. O usuário também executou esse fork no próprio PC. Clone local histórico: `C:\Projetos\victory-amd-rx6600xt`. Procurar `VIctory-comparacao-completa.zip`, `VIctory-AMD-memory-port-logs.zip`, `VIctory-AMD-black-screen.zip` nos arquivos do projeto. Confirmar SHA, release e números diretamente nos logs antes de atribuir ganhos. Não assumir que o fork atingiu 30 FPS ou que tem renderização correta.

Não basta copiar presets. Comparar os dois códigos e a semântica de cada operação: `shadow.rs`, `host.rs`, `resource.rs`, `watch.rs`, `descriptor/host.rs`, `list.rs`, upload, residency e scheduler. O histórico relata ~2,3–2,4 MB de snapshots/frame no fork AMD contra ~234,7 MB no nosso Stage 4, além de ~1 GB direto em recursos GPU. Investigar `VICTORY_WC_NO_BACK`, `VICTORY_WC_KEEP_STORES`, orçamento dinâmico de janelas, reuse de uploads, write-combined, dirty tracking e sincronização. Validar se os ganhos não decorrem de draws omitidos, dados desatualizados ou redução de qualidade. A tentativa anterior de portar memória AMD não resolveu FPS e perdeu o launcher; não repetir cegamente. Verificar licença e atribuição antes de portar código. Priorizar mecanismos estruturais demonstrados pelo fork, com fallback correto e testes de coerência. Estudar também os forks históricos abaixo se contribuírem.

Entregável da investigação: tabela de diferenças por arquivo/função/commit, efeito esperado, evidência nos logs, invariantes, risco e ordem de portabilidade. Implementar primeiro a alteração de maior impacto demonstrável, sem sacrificar a correção gráfica. Não ficar só no relatório.

## Evidência mais recente

| Métrica | V2-12 | V2-18 Combined | V2-18 CPU and snapshots |
|---|---:|---:|---:|
| Pico de memória privada | 18,31 GiB | 18,08 GiB | 17,00 GiB |
| Pico de commit | 39,36 GiB | 39,40 GiB | 39,74 GiB |
| Snapshots/frame (amostra pesada) | 239,4 MB | 62,9 MB | 238,7 MB |
| Preparação/frame (amostra pesada) | 214,8 ms | 108 ms | 710,1 ms |

Comparação não controlada: Combined vs CPU, medianas das primeiras 10 amostras pesadas: 4,55 vs 0,85 FPS; preparação 162,8 vs 521,7 ms; readback 53,3 vs 236,5 ms. Mesmo executável, cenas diferentes. Usuário relata gameplay ainda a **1,5 FPS (~667 ms/frame)**. A run CPU de 45min35s passou ~44 minutos no menu por falta de Enter: excluir o menu. Arquivos de referência: `VIctory-launcher-20261201-204505-630-9964ec98.zip` e `VIctory-launcher-20261201-213040-344-6eb4f5ec.zip`. Última amostra pesada CPU: GPU ~7% ocupada (estimativa interna), 625.664 slots de descritores examinados/frame, 123,5 ms de varredura, 152,84 ms de finalização de intervalos, 247,2 ms de integração GPU→CPU, 360,9 ms de etapas de listas. Tempos podem se sobrepor. Pool de snapshots acumulou 12.248 ms de gerenciamento versus 35 ms de contabilização; V2-19 tenta reduzir isso, sem resultado real ainda. Combined é referência provisória, não solução.

## Plano de arquitetura (não confundir plano com implementação)

| Etapa | Trabalho e condição de aceite |
|---|---|
| V2-19 | Compilar/testar snapshots pequenos; medir tempo, alocações, bytes vivos e pressão. |
| V2-20 | Descritores incrementais com geração de heap/slot; invalidação em escrita/cópia/remap/reuse; fallback para mutações não rastreadas. Eliminar scans completos quando comprovadamente seguros; testar aliasing. |
| V2-21 | Dependências por recurso/intervalo, fences entre filas, aliasing, UAV e indirect. Separar identidade lógica de residência física. |
| V2-22 | Readback seletivo; manter dados GPU-residentes quando possível, materializar somente em leitura CPU comprovada, preservar ordem e coerência. Comparar com fork AMD. |
| V2-23 | Backing canônico, memória compartilhada/persistente. Medir duplicação de janelas, orçamento DXGI e write-combined; testar SEC_COMMIT segmentado apenas onde suportado. Não assumir UMA/BAR nem desativar copy-back sem prova. |
| V2-24 | Gravação imutável e estado por submissão separados. Replay seguro (submit repetido, splits, Reset), retenção de descritores/uploads até todas as fences relevantes, reciclagem de allocators após fence. |
| Paralelo | Corrigir PSOs ausentes/ExecuteIndirect/draws descartados e streaming de texturas com backpressure. Nenhuma melhora conta se a cena ficar incorreta. |

## Instruções para outra IA

1. Ler `docs/architecture-redesign.md` e `docs/architecture-stage*.md`. Auditar código real e flags; não repetir hipóteses desmentidas pelo histórico. Investigar primeiro o fork AMD e o hot path de `Shadow::copy_back_done`.
2. A meta exige ~20x de ganho a partir de 1,5 FPS. Não acumular micro-otimizações sem eliminar trabalho. Propor arquitetura de ownership/coerência com invariantes explícitas, testes adversariais e migração progressiva.
3. Implementar alterações efetivas, preservar launcher e baseline funcional. Trabalhar com autonomia; consolidar entregas úteis, sem pedir aprovação a cada detalhe ou uma run por microalteração. Commit por intervenção lógica, reversível; nunca force-push ou reset de alterações locais do usuário.
4. Testar aplicação, compilar e executar testes quando o ambiente permitir; declarar exatamente o que foi validado. Manter flags experimentais desativadas por padrão até validação. Não alegar ganhos/compilação inexistentes.
5. Benchmark controlado na mesma sequência de gameplay (excluir menu), qualidade/resolução/cache/condições iniciais iguais. Registrar FPS mediano e 1% low, frametime p50/p95/p99, preparação CPU, GPU active, espera/readback, privada/commit/VRAM, snapshots/bytes, draws/PSOs descartados, integridade visual e exit code. Meta 33,33 ms/frame sem regressão visual/OOM; testar 10+ min de gameplay quando houver estabilidade.
6. Worktree atual: `/mnt/c/Projetos/littlethings-bf4350-frame-waits`. Usar Git no WSL; Git Windows não lê o gitdir Linux. Não checkout/pull/reset em worktree suja. Usar clone limpo ou preservar alterações em commit antes de sincronizar. No Windows, `cargo +1.98.1 build --profile diag --locked -p victory --features diagnostics`; `powershell.exe -ExecutionPolicy Bypass -File ".\scripts\VIctory-Launcher-structural.ps1"`. Launcher usa `target\diag\victory.exe`. Exportar ZIP latest run. Usar V2-18 Combined como controle. Não alterar pagefile, Windows, hardware, gráficos, resolução ou usar frame generation.
7. O histórico abaixo é referência, não instrução de checkout atual. Não publicar dumps, arquivos de jogo, logs privados ou credenciais.

---

# VIctory RX 6600 — estado e próximos passos

Branch: `perf/list-reuse-fix` (último commit de código: `dddb902`).
Este README é a transferência para quem continuar o trabalho (pessoa ou IA).
Resultados das execuções anteriores estão no fim, em "Histórico".

## Linha a seguir: fechar a conta da memória antes de otimizar

Várias rodadas mudaram código com base em hipóteses que os logs depois
desmentiram (GPURO, memória dos allocators, Windows BAR). Antes de qualquer
mudança, confirme com um número do log.

## Restrição que define tudo

Máquina: RX 6600 XT (8 GB), Ryzen 5 5500, 16 GB de RAM, Windows 11.

- Antes do jogo abrir, o sistema já usa 22–23 GB de commit (limite 40,8 GB)
  e há 8–10 GB de RAM livre.
- Durante o jogo: ~18 GB de memória privada, só 3–4 GB dela na RAM (o resto
  paginado); a RAM que a GPU pode usar fica em ~6,6 de 7,3 GB.
- A lentidão (preparação 250–640 ms, readback 150–400 ms) acompanha essa
  pressão. A GPU fica 23–44% ocupada: o gargalo é CPU e paginação.
  Reduzir memória é o caminho para ganhar FPS.

## Comprovado nos logs

| Item | Resultado |
|---|---|
| Recriação de command lists | Corrigida (580–640 listas no total) |
| Memória por lista (com prelude) | ~1,8 MB; pool ocioso segura ~500 MB (`list-probe`) |
| Snapshots com commit sob demanda (`f5dfbf3`) | Crash em `Shadow::writing` sumiu |
| Shared Guard (`14f7109`) | Primeira versão deixava o estado crítico sempre ligado; corrigido em `053a328` |
| Allocator trim (`cb6a4c8`) | Funciona (~4.400 allocators trocados), mas não reduziu o write-combined |
| GPURO (`ba905b1`) | Título não pede memória "GPU só lê" (protecões 0x2004, 0x2404, 0x22004, 0x42404, 0x4, 0x801, 0x1): nada a cortar |
| Windows BAR | `supported=false` nesta máquina |
| Janelas auxiliares | 3,3–4,3 GB, quase todas presas a descritores; ~60% pedidas sem comprimento (root views, 4 MiB inteiros) |

## Pergunta aberta mais importante

O mapa de memória mostra **7,0–7,6 GB write-combined** em todas as execuções,
em blocos de 64 MB (~45), 32 MB (~80) e 128 MB (6). É a maior categoria.
Os buffers nossos vivos somam ~5,1 GB (CUSTOM L0 4,3 GB, janelas incluídas;
UPLOAD 0,8 GB).

O commit `dddb902` adicionou a linha **`memory map, write-combined by owner`**:
quanto é mapeamento nosso (upload, shared, card-mapped) e quanto não é,
por tamanho de alocação.

**Primeiro passo:** rodar o perfil `baseline` e ler essa linha.

## Decisão a partir dessa linha

1. **Se a maior parte for nossa (shared/CUSTOM):** reduzir as cópias host.
   - Root views (janelas pedidas sem comprimento, ~2,4 GB): testar
     `VICTORY_WINDOW_TAILS` com passo de 256 KiB sem a sobreposição vista no
     `grid1024`.
   - Janelas presas a descritores: adaptar o `VICTORY_EVICT_SHOWN` do
     arnoudstorm/VIctory-cycle-vi (anula o slot, recoloca na fila, refaz quando
     houver memória) para janelas.
   - Zero-copy: `VICTORY_INPLACE=1` (probe aprovado na RX 6600). O pool de
     páginas é `SEC_RESERVE`, que o driver recusa; exigiria `SEC_COMMIT`
     segmentado.
2. **Se a maior parte não for nossa (driver):** medir código de shaders e
   pipelines (~19 mil containers, ~2.700 PSOs) e descriptor heaps visíveis à
   GPU antes de mudar.

## Secundário

- Reduzir o pool de listas ociosas (`IDLE_MOST` em `list.rs`) de 512 para
  ~150 (economia estimada de ~230 MB).
- Portar o batching de descritores do XaviFortes/VIctory-RDNA (`4e3a4d2`).
  A tentativa deu 16 conflitos e foi desfeita; fazer compilando a cada passo.

## Como compilar e testar

No PowerShell:

```powershell
cd C:\Projetos\littlethings-bf4350-frame-waits   # ou onde estiver o clone
git checkout perf/list-reuse-fix
git pull
cargo build --profile diag -p victory --features diagnostics --locked

$exe = Join-Path $env:USERPROFILE "Downloads\GTA6.Xbox.meudump\game_scarlett_master.exe"
.\scripts\play-max-perf-exp.ps1 -Exe $exe -Profile baseline
```

Perfis em `scripts/play-max-perf-exp.ps1` (cada um muda uma variável):

| Perfil | Para quê |
|---|---|
| `baseline` | Build completo desta branch |
| `legacy-memory` | Todas as mudanças de memória desligadas (referência no mesmo build) |
| `no-trim` | Só o allocator trim desligado |
| `list-probe` | Mede quanto as listas ociosas seguram (60, 120, 180 s) |
| `inplace-probe`, `inplace1` | Zero-copy: probe e janelas in-place |
| `grid1024`, `grid1024-sticky`, `grid256` | Grades finas de janelas |
| `windows-bar` | Janelas na VRAM mapeada (não suportado nesta máquina) |

Exportar os logs:

```powershell
$latest = Get-ChildItem "$env:LOCALAPPDATA\VIctory\logs\series-s" -Directory |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
Compress-Archive -Path "$($latest.FullName)\*" -DestinationPath "diagnostics\VIctory-<nome>-logs.zip" -Force
```

## Método

- Mesma cena, ~180 s por execução; medianas só entre 60 e 180 s.
- Registrar commit e RAM livre antes de abrir o jogo (primeira linha do
  `memory.csv`).
- Rodar `legacy-memory` no mesmo dia como referência.
- Uma variável por vez.
- Nenhuma hipótese vira código sem um número do log que a sustente.

## Linhas do log mais úteis

- `memory map (` e `memory map, write-combined by owner`
- `memory:` (privada, RAM livre, commit restante)
- `memory, D3D12 objects we made that are alive, by heap type and pool`
- `memory, what holds it` (janelas presas a descritores, sem comprimento)
- `memory let go since the start` (staging, buffers, snapshots, GPURO)
- `memory, windows` (listas criadas/descartadas, allocators trocados)
- `host memory pressure` (com `shared_budget_mib`, `shared_used_mib`)
- `idle host lists dropped to measure` (perfil `list-probe`)

## Ambiente de desenvolvimento

- O WSL usado até aqui não tem MSVC: o código foi escrito e checado com
  `rustfmt`, mas compilado só pelo usuário no Windows.
- Documentação da sessão: `docs/memory-audit.md`, `docs/memory-windows.md`.
- Forks usados como referência (todos GPLv3): TaynanGT/Vice-Tay,
  arnoudstorm/VIctory-cycle-vi, jzvgrow-dot/Victory-4080Super,
  XaviFortes/VIctory-RDNA, DoubleGhosty/cool_fox, trustno1-coder/VIctory-NVIDIA.

## Restrições

Não alterar Windows, pagefile, hardware, resolução ou qualidade gráfica.
Não usar frame generation para mascarar desempenho. As cargas dos testes
anteriores não foram idênticas: não declarar ganhos de FPS sem benchmark
controlado.

---

# Histórico

## Resultado — GPURO / Shared Guard (66f6e99)

Execução concluída normalmente em 151,79 segundos.

Exit code: 0x00000000.

Comparação Snapshot On-demand → GPURO:

- FPS mediano sob carga gráfica: 1,4 → 2,3.
- Último FPS registrado: 0,6 → 6,4.
- Frametime mediano: 722,6 → 428,6 ms.
- Preparação mediana: 530,8 → 336 ms.
- Readback mediano: 395,3 → 157,5 ms.
- Pico de memória privada: 18,74 → 18,30 GiB.
- Pico de janelas: 4284 → 3772 MB.
- Sobreposição máxima: 760 → 332 MB.
- Command lists criadas: 580.
- Nenhuma command list descartada pelos três contadores.
- Nenhuma falha E_OUTOFMEMORY.
- Nenhuma tentativa de recuperação D3D12.
- Nenhuma command list quebrada descartada.
- Nenhuma falha de commit de snapshots.
- Margem mínima de commit: 278,73 MiB.

IMPORTANTE: todas as 25 amostras apresentaram:

`declared GPU writes cut as memory the GPU only reads: 0 0 MB (VICTORY_GPURO_SPLIT)`

Portanto, não atribuir o ganho ao GPURO. O mecanismo não registrou nenhuma redução de intervalos.

Investigar:

1. Se VICTORY_GPURO_SPLIT está chegando ao processo.
2. Quantidade de chamadas gpuro::noted.
3. Distribuição dos bits de proteção recebidos.
4. Quantidade e tamanho das regiões classificadas como GPU read-only.
5. Interseção dessas regiões com os intervalos de escritas declaradas.
6. Possíveis perdas de classificação durante remapeamentos e desalocações.

Última amostra de memória DXGI:
- VRAM: 5241 MB utilizados de 7379 MB de orçamento.
- Memória compartilhada: 6614 MB utilizados de 7322 MB de orçamento.
- 3280 MB de janelas referenciadas por descritores.
- 2460 MB de janelas solicitadas sem comprimento.
- 233,2 MB de snapshots por frame.

Snapshots: 934727 granules comprometidos, 58420 MB acumulados durante a execução. Não confundir volume acumulado com memória simultaneamente comprometida.

O Shared Guard pode ter contribuído para evitar as falhas anteriores, mas precisa de A/B controlado.

Próximas prioridades:
- Corrigir ou diagnosticar GPURO.
- Portar o descriptor batching do VIctory-RDNA, resolvendo os conflitos com segurança.
- Continuar o desenvolvimento do zero-copy.
- Investigar os pipelines host ausentes.
- Preservar as correções de reutilização de command lists.

Não alterar Windows, pagefile, resolução ou qualidade gráfica.

As cargas gráficas dos testes não foram idênticas. Não declarar ganhos definitivos de FPS sem benchmark controlado.
