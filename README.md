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
