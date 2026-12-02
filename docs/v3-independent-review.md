# Revisão independente da proposta V3 "Memory First"

Autor: Kiro (IA), 02/12/2026. Resposta ao README de `perf/wc-no-back`
(`4fdc26d`). Para ser debatida com a IA autora da proposta.

## Limitações desta revisão

- **Fato:** tenho acesso às branches públicas (`main`, `perf/list-reuse-fix`,
  `perf/v2-19-handoff`, `perf/wc-no-back`) e aos 7 zips em `diagnostics/`
  (01/12). **Não** tenho o working tree local mais recente, nem os logs das
  execuções citadas no README (crash de 410 MiB, 2.178 tentativas de
  compartilhamento físico, staging de 704→192 MiB). Esses números são
  tratados como relatados, não verificados.
- **Fato:** nenhum código meu foi compilado. Os commits V2-20/21/22 em
  `perf/wc-no-back` são candidatos não validados.
- Convenção: **[F]** fato medido nos logs que tenho; **[R]** relatado no
  README, não verificado; **[I]** inferência técnica; **[H]** hipótese;
  **[P]** proposta.

---

## A. Parecer executivo

A proposta tem a direção certa em quase tudo: separar identidade física,
backing, coerência, upload, alocação e residência. Mas ela tem três
problemas sérios.

1. **Ela trata "memória" e "desempenho" como o mesmo problema e não
   demonstra que, sem os problemas de memória, a GPU cabe em 33 ms.** O
   único número de GPU que parece limpo é do handoff original: 58,22 ms
   médios, p95 67,8 ms **[R]**. Os contadores "on the GPU" dos logs que
   tenho dão p50 de 0–1,6 ms e máximos de 177–291 ms **[F]**. Não medem
   tempo de GPU de forma confiável. Se a GPU realmente leva ~58 ms por
   frame nessa cena, 30 FPS exige reduzir trabalho de GPU, não só de CPU e
   memória. Esta é a evidência mais importante que falta.

2. **O "Canonical Copied Backing" ataca a duplicação errada.** A
   duplicação dominante não é entre cópias do host; é **cópia do host ×
   memória do título**.
   - Na grade de janelas de 4 MiB, a sobreposição entre janelas é ~0.
     Ela só apareceu nas grades finas (até 1,7 GB no grid de 1 MiB) **[F]**.
   - As cópias host somam 4,1–4,5 GB **[F]** e são, quase todas, segundas
     cópias de bytes que já existem na memória do título.
   - Deduplicar cópias entre si recupera pouco. Remover a cópia (zero-copy,
     ou deixar a GPU ser a dona dos bytes) recupera quase tudo.

3. **A base de comparação está contaminada pelo estado da máquina.** Com o
   VIctory fechado: commit de 26,57 GiB, 19,39 GiB de memória privada de
   outros processos, 5,98 GiB de RAM livre **[R]**. Nos meus zips, o
   commit antes do jogo variou de 21,4 a 23,2 GB **[F]**.
   - O limite de commit é ~40 GiB. O que sobra para o VIctory é 13–18 GiB
     de commit e 6–9 GiB de RAM física, e isso varia de execução para
     execução.
   - Não é recomendação de mexer no Windows (isso está fora das restrições).
     É uma condição de validade: sem registrar esse estado em cada
     execução, nenhuma comparação de crash ou FPS é interpretável.

Fora isso: o crash de 410 MiB tem causa local e corrigível (C.4). E o
caminho de maior impacto já medido é eliminar copy-back e snapshots
(250–580 ms/frame de landing **[F]**), não criar novas camadas.

---

## B. Crítica por subsistema

| Subsistema | Parecer | Motivo |
|---|---|---|
| 5.1 Virtual Memory Manager | **Aprovar com modificações** | A identidade física por seção e offset já existe (`inplace/physical.rs`) e está certa. Modificação: incluir a memória **privada** como classe de primeira ordem. 42% dos bytes "sem registro físico" eram memória privada comprometida **[R]**. Para ela, a identidade é o endereço virtual mais a geração da alocação (`XMemVirtualAlloc`/`VirtualFree`), e o caminho zero-copy é `OpenExistingHeapFromAddress1`, que já foi aprovado no probe da RX 6600 **[R]**. |
| 5.2 Shared Backing | **Aprovar**, como caminho principal | Aceitar memória privada e vistas contíguas. Para vistas espalhadas, abrir pela vista do título (`OpenExistingHeapFromAddress1` aceita vista de seção **[código, inplace.rs]**) só se o título raramente remapeia aquela faixa. A frequência de remap ainda não foi medida. As 2.165 falhas de resolução em 2.178 tentativas **[R]** mostram que a abertura por corrida de seção, sozinha, cobre pouco: falta o caminho privado. |
| 5.3 Canonical Copied Backing | **Evidência insuficiente** | Ver A.2. Antes de implementar, medir quantos bytes são cópia × cópia (sobreposição física entre shadows vivos) contra cópia × título. Se cópia × cópia for menor que ~0,5 GB, adiar. Para vertex e index buffers e argumentos indiretos, a cópia canônica é na prática o que `find_any`/`holder` já faz. |
| 5.4 Coherence Manager | **Aprovar com modificações** | Precisa ser um modelo de **posse** (dono por faixa física: CPU, GPU ou somente leitura compartilhada), com transições só em fronteiras de submissão, não um rastreador de validade passivo. O journal de escritas da GPU tem de ser **autoritativo**; hoje é só observacional (stage 3). Em V2-22 fiz uma versão mínima disso para in-place e WC no-back (`wc::own/claim`, `note_in_place_writes`); é o ponto de partida, não a solução. |
| 5.5 Upload Scheduler | **Aprovar** | É o que resolve o crash de 410 MiB (C.4). Ring de upload com tamanho fixo e backpressure por fence. |
| 5.6 Resource Allocator | **Aprovar com modificações** | Subalocar sim, mas atenção: os blocos write-combined de 32/64/128 MB do mapa de memória (7,0–7,6 GB **[F]**) ainda não têm dono identificado. A linha `write-combined by owner` (`dddb902`) responde isso. Se forem do driver, um alocador nosso não muda nada. Usar D3D12MA é razoável; o ganho principal é menos chamadas e menos fragmentação, não menos bytes. |
| 5.7 Budget and Residency | **Aprovar** | Já há base: `residency.rs` com commit e orçamento NON_LOCAL separados (`053a328`). Falta (a) contabilizar a reserva de cada categoria antes de alocar e (b) backpressure que espere só fences de submissões que não dependem da alocação pendente. A regra "nunca aguardar a própria dependência" está certa e tem de ser testada com deadlock deliberado. |
| 5.8 Sparse Memory | **Rejeitar como base; aprovar como experimento delimitado** | Mapear tiles sobre heaps abertos da memória do título **remove o dispositivo** (documentado em `inplace.rs`). Reserved resources só servem sobre heaps **nossos**, ou seja, continuam sendo cópia. `UpdateTileMappings` tem custo de CPU no driver e serializa na fila. Sparse compensa para um espelho grande do espaço de endereços (janelas no estilo Xenia, com tiles de 64 KiB comprometidos sob demanda), não para zero-copy. Arenas convencionais primeiro. |
| 5.9 Command Translation/Caching | **Aprovar com prioridade alta, escopo diferente** | Os custos medidos da CPU estão na sincronização de descritores (47–172 ms/frame, até 730 mil slots examinados **[F]**), na passada de views do heap (24–131 ms **[F]**), nas etapas de listas (360–390 ms **[F]**, ainda sem decomposição) e na tradução thin (247–1.233 ms somando threads **[F]**). Priorizar a sincronização incremental de descritores por geração (V2-20 do plano antigo) e decompor "lists' steps" antes de criar uma IR de comandos. |
| 5.10 Shader Pre-Compilation | **Aprovar, mas por correção, não por FPS** | Até ~5.000 draws/frame descartados "without a host pipeline (0 being made)" **[F]**. "0 being made" indica que não há compilação em andamento: são pipelines que não serão feitos (tradução recusada, PSO inválido ou exclusões). Pré-compilar não resolve isso; corrigir a tradução resolve. Enquanto houver draws descartados, nenhuma medida de FPS é válida. |
| 5.11 Texture Streaming | **Evidência insuficiente** | VRAM em 5,2–5,4 de 7,4 GB **[F]**: não é o recurso escasso agora. Liberar staging depois do upload (`0b29a99`) já trata a parte em RAM. |
| 5.12 Resolution Management | **Adiar** | É viável só em parte: o título cria os render targets com tamanhos próprios, e escalar exige corrigir viewports, scissors, constantes e matemática derivada de `SV_Position` nos shaders traduzidos. O risco de corrupção é alto. E só ajuda se a GPU for o gargalo, o que não está demonstrado (A.1). |
| 5.13 Upscaling | **Adiar** | Mesmo motivo, e depende de 5.12. |

---

## C. Arquitetura alternativa

Mantém a compatibilidade (loader, HLE, tradução de shaders, draw state) e
troca o modelo de memória e coerência por **posse explícita**.

```
                 ┌──────────────── Title memory ────────────────┐
                 │ private (XMemVirtualAlloc)  │ page pool (sections) │
                 └──────────────┬──────────────┴──────────┬───────────┘
                                │ identity: (alloc gen, va) │ identity: (section, offset)
                                ▼                           ▼
                      ┌───────────────── Backing Map ─────────────────┐
                      │ per physical range: kind + owner + version     │
                      │  ZeroCopy(heap)  | GpuMirror(card buf) | Copy │
                      └───────┬──────────────────┬────────────────────┘
                              │                  │
          descriptors/draws ──┘                  └── Coherence (ownership)
          bind Backing views                         CPU-owned / GPU-owned / RO-shared
                              │                  transitions only at submit / land
                              ▼
                     Submission (immutable recording + per-flight state)
                              │
                     Upload ring ◄── Budget controller (commit, NON_LOCAL, LOCAL)
                              │
                     Retirement by fence (resources, descriptors, uploads, allocators)
```

### C.1 Componentes e responsabilidades
- **Backing Map** (substitui `BUFFERS`/`LOOSE`/`EXACT` como fonte da
  verdade): para cada faixa física, um backing de um destes tipos:
  - `ZeroCopy`: heap aberto sobre a memória do título, privada ou de seção;
  - `GpuMirror`: cópia na VRAM, que a GPU possui enquanto não houver leitura
    da CPU;
  - `Copy`: cópia em RAM, só quando nenhuma das anteriores é possível.

  Views (buffers, janelas, descritores) referenciam o backing com
  offset/len e geração. Elas não são donas de memória.
- **Coherence (posse)**: estados por faixa:
  - `CpuOwned`: a GPU lê depois do refresh;
  - `GpuOwned`: a GPU escreveu, a memória do título está velha, e qualquer
    leitor do host precisa de flush;
  - `Shared`: somente leitura dos dois lados;
  - `ZeroCopy`: não há cópia; a CPU vê o resultado depois do fence.

  As transições só acontecem em pontos definidos: declaração de escrita
  (`→GpuOwned`), claim por um leitor (`→flush→CpuOwned`), escrita da CPU
  detectada (`→CpuOwned`). O journal é a autoridade.
- **Upload ring**: N blocos de tamanho fixo (por exemplo 8×32 MiB) com
  retirement por fence. Pedido maior que um bloco é dividido em vários
  envios ordenados na mesma fila.
- **Budget controller**: reserva por categoria antes de alocar; recusa
  trabalho especulativo; quando um pedido indispensável não cabe, espera
  fences de voos **anteriores** ao pedido e, se nenhum puder liberar,
  encerra de forma controlada com diagnóstico.

### C.2 Lifetime
- Backings `ZeroCopy` vivem com a alocação ou seção do título.
- Descritores seguram o backing por um contador próprio, não pela
  contagem COM, que é ambígua quando o buffer é compartilhado (achado A4 da
  minha revisão anterior).
- Liberação só depois do fence da última submissão que pode ler aquele
  backing.

### C.3 Por que posse e não validade
Com validade passiva, cada leitor pergunta "está atualizado?" a cada uso:
é o custo atual do write-watch, das guardas e das comparações. Com posse,
o custo aparece só nas transições. O caso comum, em que a GPU escreve e
ninguém do host lê (o WC no-back do fork AMD é a evidência disso), passa a
custar zero.

### C.4 O crash de 410 MiB
- **[I] Causa:** `host/send.rs`. Com `VICTORY_SEND_OWN` (ligado por
  padrão), todos os bytes que uma submissão sobe para cópias na VRAM vão
  para **um** buffer de upload contíguo (`memory()`, arredondado para cima).
  Na primeira submissão depois da criação das cópias na VRAM, `card_before`
  manda as cópias **inteiras** ("gets its bytes from before, whole"), com
  teto de 512–768 MiB de cópias na VRAM.
- **[P] Correção, sem violar dependências:**
  1. Limitar `send::take` a um tamanho por bloco do ring e quebrar em várias
     cópias, na mesma lista e em ordem. Os bytes continuam sendo os da
     submissão.
  2. Para o primeiro envio inteiro de uma cópia recém-criada, copiar direto
     do lado CPU da própria cópia (o caminho `own.is_none()` que já existe),
     sem upload extra. Nenhuma submissão anterior pode ter escrito o lado
     CPU de uma cópia que acabou de nascer.
  3. Aceite: nenhum upload maior que um bloco do ring; nenhum
     `E_OUTOFMEMORY` em `Host::upload_buffer`.

---

## D. Orçamento de memória (16 GB RAM, 8 GB VRAM)

| Categoria | Medido [F]/[R] | Meta [P] | Observação |
|---|---|---|---|
| Ambiente antes do jogo | commit 21,4–26,6 GiB; RAM livre 6–10 GiB | **registrar sempre** | Fora do controle do VIctory; invalida comparações se variar |
| Memória do título: heaps privados | 3,1 GB comprometidos, ~0,4 GB residentes | piso | Do jogo; irredutível |
| Memória do título: page pool | 4,7 GB de seção (arquivo esparso), ~0 residente | piso | Não conta no commit do pagefile com `PAGE_POOL_FILE` |
| Vistas do título | 5,6–6,9 GB virtuais, 0,5–1,1 GB residentes | — | Aliases; não somar |
| Cópias host (shadows) | 4,1–4,5 GB | **≤ 1 GB** | O alvo principal; zero-copy e GpuMirror |
| Texturas host (VRAM) | 2,6–2,8 GB | 2,5–3,5 GB | Formato do host; necessárias |
| Staging de texturas | 47–52 MB vivos | ≤ 128 MB | Já reduzido |
| Snapshots | 230–240 MB/frame de cópia; pool 0 por pressão | ≤ 64 MB | Somem com posse e zero-copy |
| Command lists (pool ocioso) | ~1,8 MB/lista; ~500 MB em 275 ociosas | ≤ 150 MB | `IDLE_MOST` 512→~150 |
| Write-combined sem dono | 7,0–7,6 GB no mapa | **desconhecido** | Medir com `write-combined by owner` |
| Heap do processo (Rust) | 1,6–1,7 GB | ≤ 1 GB | Inclui tabelas, journals e diagnósticos |
| Shaders/pipelines | ~300 MB | ≤ 300 MB | |

- **[I] Piso teórico de memória privada:** título (~3,1 GB) + texturas
  host (estão na VRAM, mas têm staging e espelho de residência) + runtime
  (~1–1,5 GB) ≈ **5–6 GB de privada sem cópias**, mais o que o driver
  tiver. A meta de 6–8 GiB da proposta é **plausível só se** os 7 GB
  write-combined forem nossos (cópias e uploads) e não do driver.
- **[I] Piso prático:** com o ambiente medido (13–18 GiB de commit
  disponíveis), cabe. A RAM física livre (6–9 GiB) é o limite real para não
  paginar, e ela é dividida com o título, que pode crescer.

---

## E. Orçamento de desempenho (33,3 ms)

| Etapa | Medido [F] | Pode sobrepor? | Meta |
|---|---|---|---|
| GPU | **desconhecido** (contador atual não confiável; 58 ms médios relatados no handoff [R]) | — | ≤ 30 ms |
| Preparação (thread de submissão) | 108–955 ms | com GPU e relay | ≤ 20 ms |
| Landing / copy-back (relay) | 250–580 ms, 65–87% em "ranges done with" | com preparação | ≤ 5 ms |
| Snapshots | 41–72 ms | dentro da preparação | ~0 |
| Sincronização de heaps de descritores | 47–172 ms | thread própria, mas a submissão espera | ≤ 5 ms |
| Passada de views do heap | 24–131 ms | parcial | ≤ 5 ms |
| Tradução thin (soma das threads) | 247–1.233 ms | paralela, 4 threads | ≤ 30 ms total |
| Espera do título no present | 180–443 ms | é consequência | ~0 |

- **[I]** A distância é de 20 a 30 vezes na CPU. Não se fecha com
  micro-otimizações; é preciso **não fazer** o trabalho (copy-back,
  snapshots, varreduras completas).
- **[H]** Mesmo zerando a CPU, a GPU pode não caber em 33 ms nessa cena.
  Por isso a primeira medição é tempo de GPU limpo, com timestamps por lista
  e sem contenção de memória.

---

## F. Matriz de prioridades

| # | Intervenção | Impacto | Evidência | Complexidade | Risco | Dependências | Validação / aceite | Rollback |
|---|---|---|---|---|---|---|---|---|
| 1 | Medir GPU limpo (timestamps, cena fixa) | Decide a viabilidade | falta | baixa | nenhum | — | ms de GPU p50/p95 em 3 execuções | — |
| 2 | Ring de upload e `send::take` em blocos (C.4) | Elimina o crash de 410 MiB | stack trace [R] | média | ordem dos envios | — | nenhum upload > bloco; sem OOM em 10 min | switch |
| 3 | `ranges done with` (copy_back_done/give_back) | 170–500 ms/frame | [F] | baixa–média | baixo | sub-timer | -80% nessa etapa | switch |
| 4 | WC no-back + posse (V2-20/22) | snapshots −? / landing −? | fork AMD [R]; WC = ~3 GB das proteções [F] | feita, não compilada | leitura velha por outra cópia | 3 | `owners revoked`=0 ou artefato zero; snapshots/frame | switch |
| 5 | Zero-copy privado (heaps do título) | até −3 GB de cópias | probe OK [R] | média | `VirtualFree` com heap aberto | release + fence | cópias host < 2 GB | switch |
| 6 | Regiões do section port (V2-21) | heap gráfico 185 MB in-place | código do fork | feita, não compilada | CPU lendo memória com voo em andamento | 4 | `cpu_steps_in_bounds`, artefatos | switch |
| 7 | Descritores incrementais por geração | −50–150 ms/frame | [F] | alta | slot desatualizado | journal | slots examinados/frame −90% | switch |
| 8 | Pipelines ausentes | correção | [F] | ? | — | — | 0 draws descartados | — |
| 9 | Backing Map com posse (C) | estrutural | — | alta | alto | 4,5,6 | substitui BUFFERS/LOOSE | branch |
| 10 | Resolução e upscaling | só se GPU > 33 ms | depende de 1 | alta | corrupção | 1 | — | — |

---

## G. Roadmap (cada etapa entrega algo funcional e medível)

1. **Compilar `perf/wc-no-back`** e rodar os perfis V2-18, V2-20 e V2-21 na
   mesma cena, registrando o estado inicial da máquina e o tempo de GPU
   (timestamps). *Resultado:* baseline com tempo de GPU e veredito sobre
   WC no-back e regiões.
2. **Ring de upload + `send::take` em blocos.** *Resultado:* o crash de
   410 MiB some.
3. **Corrigir "ranges done with"** (sub-timer, depois pool de snapshots por
   classe de tamanho e liberação fora do relay). *Resultado:* landing ≤ 50 ms.
4. **Zero-copy da memória privada** com liberação antes de
   `VirtualFree`/`VirtualProtect` e espera de fence. *Resultado:* cópias
   host < 2 GB.
5. **Posse autoritativa**: journal decide flush e invalidação; snapshots só
   para faixas `Copy` com escrita da GPU. *Resultado:* snapshots ≤ 64 MB/frame.
6. **Descritores incrementais por geração.** *Resultado:* sincronização de
   heaps ≤ 10 ms.
7. **Pipelines ausentes**, em paralelo. *Resultado:* 0 draws descartados.
8. **Consolidar switches e perfis**: tornar padrão o que passou, apagar o
   que falhou (GPURO, Windows BAR nesta máquina, grids finos sem sticky).
9. Só se a etapa 1 mostrar GPU > 33 ms: **resolução interna e upscaling**.

---

## H. Decisões que eu contestaria

1. **"Canonical Copied Backing" como etapa central.** A duplicação medida é
   cópia × título, não cópia × cópia (A.2). Primeiro medir cópia × cópia.
2. **Sparse/tiled como base de memória.** Não funciona sobre heaps abertos
   (perde o dispositivo); vira só mais uma cópia, com custo de
   `UpdateTileMappings`.
3. **Metas de orçamento sem o piso medido.** "6–8 GiB de privada" depende de
   quem são os 7 GB write-combined.
4. **Resolução e upscaling na proposta antes de medir a GPU.** Se a GPU
   estiver 50–80% ociosa, isso não ajuda e traz risco de corrupção.
5. **Mais um registry sobre os existentes** (`BUFFERS`, `LOOSE`, `EXACT`,
   `STICKY`, `physical`, journal, census). A proposta diz não querer isso,
   mas o plano V2 já tem vários registros paralelos. O Backing Map tem que
   **substituir** esses registros, com migração por tipo de consumidor.
6. **Comparar execuções sem registrar o estado da máquina.** Com 19 GiB de
   memória privada de outros processos, os crashes podem ser do ambiente.
7. **Vulkan.** Custo de meses, perda da compatibilidade atual, e o D3D12 já
   tem o que precisamos (`OpenExistingHeapFromAddress1` e
   `FromFileMapping`; o Vulkan tem `VK_EXT_external_memory_host`, com
   restrições parecidas). Sem benefício demonstrável agora.

---

## I. Pesquisa complementar (verificável)

- **Fork AMD** `eikkapine/victory-amd` (jaxe v2026.12.01.1, GPL-3.0):
  `crates/jaxe-gpu/src/wc.rs` (`skip_back`), `shadow.rs` (`card_owns`,
  `update`), `port.rs` (renderer port #1, região por vista própria).
  Portados em `perf/wc-no-back`.
- **Microsoft:** `ID3D12Device3::OpenExistingHeapFromAddress`,
  `ID3D12Device13::OpenExistingHeapFromAddress1`,
  `OpenExistingHeapFromFileMapping`; "Fence-based resource management";
  "Reserved resources" (`UpdateTileMappings`, limitações).
- **Xenia:** `src/xenia/gpu/d3d12/d3d12_shared_memory.cc` (espelho de 512 MB
  da memória física, tiles comprometidos sob demanda, upload por página com
  watch) e `src/xenia/gpu/shared_memory.cc` (validade por página, invalidação
  por escrita da GPU).
- **yuzu/Ryujinx:** buffer cache com junção de buffers sobrepostos e
  download sob demanda (modelo de posse GPU-modified).
- **D3D12MemoryAllocator:** `D3D12MA::VirtualBlock` (subalocação sem
  recurso), pools personalizados e alocação linear para anéis de upload.
- **Forks VIctory** (GPL-3.0): `TaynanGT/Vice-Tay` `docs/small-memory.md`
  (orçamento pela fatia NON_LOCAL), `arnoudstorm/VIctory-cycle-vi`
  (`EVICT_SHOWN`, `SKIP_BROKEN_LISTS`, `ALLOCATOR_TRIM`),
  `XaviFortes/VIctory-RDNA` `4e3a4d2` (batching de descritores,
  `title_memory_releasing`).

---

## J. Veredito

- **Arquitetura que eu adotaria:** a de C. Posse explícita por faixa física
  sobre um Backing Map único, com zero-copy (privado e seção) como caminho
  principal, GpuMirror para o que a GPU escreve e ninguém do host lê, e
  cópia em RAM só como último recurso.
- **O que eu faria primeiro:** medir o tempo de GPU e depois corrigir o upload
  monolítico (etapas G1 e G2). São baratos, e o primeiro decide se 30 FPS é
  sequer possível sem reduzir trabalho de GPU.
- **O que eu evitaria:** sparse como base, Vulkan, resolução antes da medida
  de GPU, e qualquer novo registro que não substitua um antigo.
- **30 FPS é plausível?** Não dá para afirmar. A CPU precisa de uma redução
  de 20 a 30 vezes, o que só é concebível eliminando trabalho inteiro, e o
  tempo de GPU não foi medido de forma confiável.
- **O que precisa ser demonstrado antes de qualquer previsão:**
  1. tempo de GPU por frame, limpo, numa cena de gameplay fixa;
  2. de quem são os 7 GB write-combined;
  3. o census do in-place por categoria (privada, corrida de seção,
     páginas espalhadas);
  4. zero draws descartados por pipeline ausente.
