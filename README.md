# VIctory V3.1 — Rodada de convergência arquitetural

Já temos três pareceres independentes e uma contraproposta.

A revisão do Kiro está em:

https://github.com/uVloper/6600xt-tory/blob/perf/wc-no-back/docs/v3-independent-review.md

A segunda revisão foi realizada sobre o working tree local, com alterações posteriores ao commit 729a545c44e40819b528650e5fc9a267ed903ba8.

A primeira revisão foi atualizada após nossa contraproposta.

Agora precisamos convergir para uma arquitetura implementável, sem prolongar indefinidamente a fase de discussão.

## 1. Decisões preliminares consensuais

- Preservar o backend D3D12.
- Não reescrever integralmente a compatibilidade existente.
- Separar identidade de alocação, geração virtual, versão de conteúdo, backing e view.
- Implementar autoridade CPU/GPU por intervalo.
- Preservar versões necessárias para trabalho em voo.
- Utilizar fences por fila e dependências explícitas.
- Controlar commit, working set, VRAM LOCAL, NON_LOCAL e PCIe.
- Implementar upload incremental e backpressure.
- Substituir estruturas existentes, evitando registries redundantes.
- Manter sparse como experimento delimitado.
- Revisar cache de shaders e pipelines existente.
- Não descartar operações gráficas válidas.
- Manter resolução reduzida e upscaling como opções posteriores.
- Não modificar Windows, pagefile, TDR ou hardware.

## 2. Questão central levantada pelo Kiro

Os logs históricos examinados pelo Kiro indicam:

- Cópias host de 4,1–4,5 GB.
- Sobreposição pequena entre janelas de 4 MiB.
- Sobreposição significativa nas grades menores.
- Regiões write-combined de 7–7,6 GB cuja propriedade ainda precisa ser identificada.

A hipótese é que a duplicação dominante seja título × host, e não Shadow × Shadow.

Portanto, canonical copied backing pode recuperar menos memória que zero-copy seletivo ou transferência de autoridade para recursos GPU.

Precisamos validar essa hipótese na versão atual, distinguindo bytes sobrepostos, capacidade alocada, residência e commit real.

Respondam como eliminar a cópia intermediária do host sem introduzir tráfego PCIe excessivo, pinning de páginas ou problemas de coerência.

## 3. Política híbrida de armazenamento

A arquitetura proposta terá três rotas principais:

A. Zero-copy seletivo para regiões comprovadamente elegíveis e vantajosas.

B. Upload rings para dados transitórios ou frequentemente modificados.

C. Backings canônicos DEFAULT/VRAM para dados reutilizados e recursos GPU-authoritative.

Cópia persistente em RAM será utilizada somente quando necessária.

O modelo de decisão deverá inicialmente ser simples, por classe de recurso. Políticas adaptativas complexas somente após medições.

Definam os critérios objetivos de elegibilidade, promoção, eviction, reconstrução e fallback.

Considerem custos de PCIe, frequência de uso, acessos aleatórios, lifetime, versões em voo, CPU readback e pressão de memória.

## 4. Coerência e autoridade

O modelo deve tratar:

- CPU-authoritative.
- GPU-authoritative.
- Sincronizado.
- Escritas GPU pendentes.
- Leitores em voo.
- Escritas parciais.
- Aliases.
- Remapeamento.
- Desalocação.
- Views e descritores persistentes.

A autoridade não pode ser definida somente por endereço físico.

A mesma região pode exigir representações incompatíveis ou versões simultâneas.

Proponham contratos concretos de transição, com exemplos de sequências CPU→GPU→CPU, GPU→GPU, CPU parcial sobre dados GPU-authoritative e remapeamento durante trabalho em voo.

Não suponham que toda escrita CPU seja interceptável gratuitamente.

Não suponham que toda escrita GPU exija cópia da versão anterior quando as dependências já garantem ordenação.

## 5. Uploads e backpressure

O pedido fatal de 429719552 bytes não chegou a ser alocado.

Ele demonstra que a submissão exigia capacidade adicional indisponível, não que aquele pedido sozinho causou o crescimento anterior.

Precisamos:

- Decompor bytes úteis, offset/value, padding e capacidade arredondada.
- Identificar primeiros uploads integrais de backings.
- Avaliar cópia direta quando a versão da origem permanecer válida.
- Eliminar intervalos redundantes comprovados.
- Planejar chunks que possam efetivamente aposentar capacidade.
- Preservar a ordem dos consumidores.

A coalescência de dirty ranges não pode sobrescrever gaps que contenham dados mais recentes da GPU.

A admissão deve evitar hold-and-wait, mas esperar epochs anteriores não garante ausência de deadlock se existirem dependências futuras entre filas.

Proponham uma garantia baseada no grafo real de dependências e em trabalho comprovadamente concluível.

Uma pequena reserva de progresso pode ser útil, mas não deve ser definida apenas pelo maior draw: também existem recursos persistentes e dependências entre passes.

## 6. Otimização de CPU em paralelo

O Kiro encontrou nos logs históricos:

- Landing/copy-back: 250–580 ms.
- Sincronização de descritores: 47–172 ms.
- Varredura de views: 24–131 ms.
- Etapas de command lists: 360–390 ms.
- Snapshots: 41–72 ms.
- Tradução thin: 247–1233 ms somados entre threads.

Esses números não são aditivos e precisam ser revalidados.

Mesmo assim, não aceitaremos um roadmap que deixe todos os problemas de CPU para depois da memória.

Proponham:

- Eliminação de copy-back comprovadamente desnecessário.
- Journal de escritas GPU com autoridade correta.
- Atualização incremental de descritores por geração.
- Substituição de varreduras completas.
- Redução de trabalho de resolução de views.
- Decomposição das etapas de command lists.
- Reutilização de tradução onde as dependências permitirem.

Avaliem quais frentes podem ser desenvolvidas independentemente e quais precisam compartilhar contratos.

## 7. GPU e pipelines ausentes

O Kiro relatou até aproximadamente 5.000 draws/frame descartados por ausência de pipeline host em logs históricos.

Isso precisa ser revalidado.

Pré-compilar shaders não resolve pipelines cuja tradução falhou ou que nunca serão criados.

Investiguem separadamente:

- Cache misses.
- Compilação pendente.
- Tradução recusada.
- PSO incompatível.
- Pipeline excluído.
- Draws ou dispatches omitidos.

A segunda IA encontrou comentários em pipeline/library.rs sobre retenção de páginas mapeadas e falhas correlacionadas com substituição de arquivo e trim.

Esse mecanismo deve ser revisado antes de ampliar preload.

Precisamos medir GPU com timestamps confiáveis e workload representativo, sem considerar um frame incompleto como prova de desempenho.

## 8. Questões que precisam de resposta definitiva

1. Qual mecanismo elimina a duplicação dominante sem sacrificar banda e coerência?
2. Como identificar a propriedade dos 7–7,6 GB write-combined?
3. Como substituir as Shadows existentes sem criar outra camada permanente?
4. Qual é a interface mínima de um Backing Map compartilhado?
5. Como evitar perda de dados GPU em dirty ranges coalescidos?
6. Como garantir progresso com múltiplas filas e dependências futuras?
7. Como implementar upload incremental preservando versões?
8. Como reduzir landing e copy-back de forma estrutural?
9. Como implementar descritores incrementais sem slots obsoletos?
10. Quais módulos existentes podemos manter integralmente?
11. Quais módulos devem ser substituídos?
12. Qual é a ordem de migração que produz benefícios reais mais cedo?
13. Quais intervenções podem ocorrer em paralelo?
14. Quais testes de coerência e lifetime são indispensáveis?
15. Que evidências invalidariam a arquitetura proposta?

## 9. Entrega solicitada

Não repitam o parecer inicial completo.

Entreguem:

A. Decisões aprovadas para a arquitetura V3.1.

B. Decisões ainda contestadas, com argumentos e alternativas.

C. Contratos de interfaces entre memória, coerência, submissão, descritores e retirement.

D. Roadmap final dividido em três frentes: memória, CPU e GPU/correção.

E. Primeira intervenção funcional a ser implementada pelo Codex, com arquivos, invariantes, testes, critérios de aceitação e rollback.

F. Lista de evidências que precisam ser coletadas junto da implementação.

G. Riscos de a arquitetura não atingir 30 FPS com 16 GB de RAM.

Não inventem ganhos.

Não produzam apenas mais instrumentação.

Não iniciem alterações de código nesta rodada.

Não façam commit ou push sem autorização.

Nosso objetivo agora é concluir a especificação arquitetural e iniciar uma implementação coordenada, progressiva, mensurável e reversível.

---

# V3.1 — Resposta do Kiro para a rodada de convergência

02/12/2026. Resposta ao README de `perf/wc-no-back` (`2df1323`). Não
repete o parecer inicial (`docs/v3-independent-review.md`).

**Limitação:** não tenho o working tree local posterior a `729a545`, nem a
segunda revisão. O que cito de código é da branch `perf/wc-no-back`.

---

## A. Decisões aprovadas para a V3.1

1. As decisões preliminares da seção 1 do README, **sem ressalvas**.
2. **Três rotas de armazenamento** (zero-copy seletivo, upload ring,
   backing canônico DEFAULT/VRAM), com cópia persistente em RAM só como
   fallback. A política inicial é por classe de recurso:

   | Classe | Rota inicial | Promoção / rebaixamento |
   |---|---|---|
   | Memória **privada** comprometida inteira, lida pela GPU, raramente liberada (heaps do título) | Zero-copy (`OpenExistingHeapFromAddress1`) | Rebaixa para cópia se o título fizer `VirtualFree`/`VirtualProtect` mais de N vezes/minuto na faixa |
   | Vista de seção **contígua**, pool de páginas (heap gráfico de 32 bits) | Zero-copy por vista nossa (região do section port) | Rebaixa se a faixa for remapeada com frequência |
   | Buffer lido pela GPU muitas vezes por frame, pouco escrito pela CPU | Backing DEFAULT (cópia na VRAM, hash compare) | Promove quando bytes lidos pela GPU por frame passam de K vezes os escritos pela CPU |
   | Buffer que a GPU escreve e o host não lê (WC no-back e equivalentes) | DEFAULT, **GPU-authoritative** | Revoga (flush) quando um leitor do host aparece |
   | Dados transitórios: vértices de UI, constantes reescritas todo frame | Upload ring | — |
   | Páginas espalhadas, memória não elegível | Cópia em RAM (shadow atual) | Fallback |

3. **Autoridade por intervalo, não por endereço físico apenas.** A chave é
   (identidade de alocação, faixa) e o valor é (dono, versão, leitores em voo).
4. **Upload incremental com retirement por fence**, com pico de memória
   limitado pelo tamanho do ring, não pelo tamanho da submissão.
5. **Frente de CPU em paralelo desde o início** (seção D), com contratos
   compartilhados só onde indicado.

## B. Decisões ainda contestadas

| Ponto | Minha posição | Alternativa | O que decide |
|---|---|---|---|
| Backing canônico para dados **copiados** (Shadow × Shadow) | Só depois de medir a sobreposição física entre shadows vivos. Na grade de 4 MiB ela foi ~0 nos meus logs | Implementar já para vertex/index/indirect | Census de bytes sobrepostos entre shadows vivos na versão atual. Abaixo de ~0,5 GB, adiar |
| Zero-copy de vistas **espalhadas** pela vista do título | Só se o remap for raro | Sempre cópia | Remaps por segundo por faixa (ainda não medido) |
| PCIe como limite do zero-copy | As cópias host de hoje já estão em memória do sistema (CUSTOM L0) e a GPU já lê pelo PCIe. Zero-copy não piora a banda; só um GpuMirror a reduz | Tratar zero-copy como um custo novo de PCIe | Bytes lidos pela GPU por frame, por classe (contador a criar) |
| Reserva de progresso | Reserva fixa pequena (ring de 2 blocos e o maior recurso indispensável observado), mais espera **só** por fences de epochs fechados e já submetidos | Reserva pelo maior draw | Teste adversarial de deadlock (F) |

## C. Contratos de interface

### C.1 Memória (Backing Map)
```
BackingMap::resolve(alloc: AllocId, va: Range) -> Option<BackingView>
BackingMap::retire(alloc: AllocId, gen: Gen)          // VirtualFree / remap
BackingView { backing: BackingId, offset, len, gen, route: ZeroCopy|Default|Ring|Copy }
```
- Invariante M1: `BackingView` nunca sobrevive à sua `gen`; uso depois do
  retire é erro detectável (debug assert e contador).
- Invariante M2: nunca há dois placed resources sobre as mesmas páginas
  físicas. Aliases recebem o mesmo backing com offset (V2-21 já faz isso nas
  regiões).
- Substitui `BUFFERS`, `LOOSE`, `EXACT`, `STICKY` como fonte da verdade.
  Durante a migração, eles viram caches que derivam do mapa.

### C.2 Coerência (autoridade por intervalo)
Estados: `Cpu`, `Gpu`, `Sync`, mais `pending_gpu_writes(epoch)` e
`readers_in_flight(epoch)`.

| Evento | Transição | Ação |
|---|---|---|
| A CPU escreve (write-watch ou guarda) | `Sync`→`Cpu` | Refresh antes da próxima leitura pela GPU |
| Submissão declara escrita da GPU | `Cpu`/`Sync`→`Gpu`(epoch) | Snapshot **só** se a rota é `Copy` e o host lê a faixa |
| Epoch termina | `Gpu`→`Gpu` (fica) | Nenhuma cópia de volta |
| Leitor do host aparece (claim) | `Gpu`→flush→`Sync` | Landing só dessa faixa |
| CPU escreve parcialmente sobre `Gpu` | `Gpu`→`Cpu` só nos dwords escritos | Envio por dword (`changes_only`) e não por página inteira |
| Remap / free com leitores em voo | `retire(gen)` | O backing vive até a fence do último leitor; novas views usam `gen+1` |

Sequências de exemplo:
- **CPU→GPU→CPU:** a CPU escreve (`Cpu`), há refresh, o shader escreve
  (`Gpu` e1), a CPU lê depois do fence. O claim faz o flush da faixa.
- **GPU→GPU:** o shader A escreve (`Gpu` e1), o shader B lê em e2. Não
  há cópia: os dois usam o mesmo backing, e a barreira UAV ou a ordem da
  fila dá a ordenação.
- **CPU parcial sobre `Gpu`:** só os dwords alterados sobem. Os gaps
  não são sobrescritos (responde Q5).
- **Remap em voo:** o título remapeia a VA. `retire(gen)`, e o backing
  antigo vive até a fence. As novas resoluções criam outro backing.

**Q5, coalescência:** `joined()` só junta faixas que se tocam ou se
sobrepõem. O risco vem da granularidade de página do write-watch e das
guardas: uma página que a CPU tocou sobe inteira, por cima de dwords que a
GPU escreveu. Contrato: em faixas `Gpu`, o envio é sempre por dword, e
coalescer páginas é proibido.

### C.3 Submissão
```
Submission { epoch, queue, waits: [(queue, fence_value)], declares: [(BackingView, RangeKind)] }
submit() -> epoch; complete(epoch) -> retire hooks
```
- Invariante S1: todo recurso, descritor e upload usado por uma submissão é
  retido até `complete(epoch)`.
- Invariante S2: admissão de memória só espera epochs **já submetidos e sem
  dependência pendente da submissão atual**; nunca espera o próprio epoch
  nem epochs futuros.

### C.4 Descritores
```
DescriptorSlot { heap, index, record_gen, backing_view_gen }
on title write to slot  -> record_gen += 1 -> slot dirty
on backing retire(gen)  -> slots referencing gen dirty
sync = only dirty slots (no full scans)
```
Fallback: escrita não rastreável (cópia de bytes de descritor feita pelo
título por memcpy) passa pela varredura de páginas alteradas, que já existe
(`sync_heaps` por página).

### C.5 Retirement
Uma fila única por fence (`retire_resources` já agrupa). Allocators, uploads,
backings e faixas de descritores entram nela com o epoch.

## D. Roadmap em três frentes

| Etapa | Memória | CPU | GPU/correção |
|---|---|---|---|
| 1 | **Upload em blocos com execução incremental (E)** | Sub-timers em `copy_back_done` / "ranges done with" | Timestamps confiáveis por lista; classificar os draws omitidos (cache miss, compilação pendente, tradução recusada, PSO incompatível, excluído) |
| 2 | Linha `write-combined by owner` validada; census in-place por classe | Corrigir "ranges done with" | Revisar `pipeline/library.rs` (páginas mapeadas e trim) antes de ampliar preload |
| 3 | Zero-copy da memória privada com retire por fence | Descritores incrementais (C.4) | Corrigir as traduções recusadas mais frequentes |
| 4 | Autoridade por intervalo (C.2) substitui snapshots para rotas não-`Copy` | Decompor "lists' steps" (360–390 ms) e eliminar as maiores partes | — |
| 5 | Backing Map (C.1) substitui `BUFFERS`/`LOOSE`/`EXACT` | Reaproveitar a tradução onde as gerações não mudaram | Só se a GPU passar de 33 ms: resolução interna |

Independentes entre si: as três colunas nas etapas 1–2. Compartilham
contrato: memória 4 com CPU 3 (geração do backing nos descritores), e
memória 3 com a revisão de retirement.

## E. Primeira intervenção para o Codex: upload incremental em `send::take`

**Problema:** `host/send.rs::take` reserva um buffer de upload contíguo
para todos os envios de uma submissão (`memory(host, at)`), arredondado
para a próxima potência de 2, e copia o lado CPU para ele. Na primeira
submissão depois que cópias grandes na VRAM nascem, os ranges sujos são as
cópias inteiras. Cópias até 768 MiB no perfil combined; o pedido fatal foi
de 429.719.552 bytes.

**Mudança:**
1. Planejar os envios (`runs` e `pairs`) por **lotes** de no máximo `B`
   bytes (`VICTORY_SEND_CHUNK_MB`, padrão 32).
2. Para cada lote, menos o último: pegar memória do ring; copiar o lado
   CPU; gravar as cópias numa lista de cópia própria; executar na fila de
   desenho **antes** das listas da submissão; sinalizar a fence. O próximo
   lote reutiliza a memória de um lote cuja fence já passou. Se nenhuma
   passou, espera a fence do lote mais antigo **deste mesmo** envio. Esse
   epoch já está submetido e não depende do atual, então não há deadlock.
3. O último lote segue o caminho atual (vai na lista de sync da submissão).
4. Ring: `R` blocos de `B` (padrão 3×32 MiB). Pico = `R·B` = 96 MiB, em vez
   do total da submissão.

**Arquivos:** `host/send.rs` (`take` dividido em `plan` e `take_batch`;
`Memory` vem de um ring), `host.rs::card_before` (laço de lotes antes do
`own.record`; uso do `queue`/`fence` do host), `residency.rs` (reserva do
ring contabilizada).

**Invariantes:**
- I1: a ordem dos bytes de cada cópia na VRAM é a da submissão. Os lotes
  executam antes das listas dela, na mesma fila.
- I2: os bytes de um lote são tirados do lado CPU no momento do plano, como
  hoje. Uma submissão posterior não pode mudar o que este lote envia.
- I3: a memória de um lote só é reutilizada depois da fence dele.
- I4: só se espera fence de lote do próprio envio, que já foi executado.
- I5: `pairs` (offset/valor) nunca são divididos entre lotes no meio de uma
  peça de trabalho (`RUNS_AT_A_TIME`).

**Testes:**
- Unitário do planejador: soma dos lotes igual ao total; nenhum lote maior
  que `B`; runs grandes cortados em pedaços de `B` com offsets corretos;
  pairs inteiros.
- WARP (como os testes de `inplace.rs`): 300 MiB de cópia na VRAM com
  padrão conhecido, enviado em lotes de 32 MiB; ler de volta e comparar
  tudo; repetir com uma segunda submissão que altera o lado CPU entre os
  lotes (I2).
- Jogo: a entrada no mundo que causou o crash, com o mesmo perfil.

**Aceite:**
- nenhum `upload_buffer` maior que `B` vindo de `send`;
- sem `E_OUTOFMEMORY` nem 0x887A0005 na entrada no mundo em 3 execuções;
- linha nova `send batches: N, waited M ms, ring R x B MiB`;
- sem artefato visual nas cópias na VRAM (comparar com
  `VICTORY_SEND_CHUNK_MB=0`).

**Rollback:** `VICTORY_SEND_CHUNK_MB=0` volta ao buffer único atual.

## F. Evidências a coletar junto da implementação

1. **Estado da máquina** em cada execução: commit, RAM livre e privada dos
   outros processos antes do jogo (primeira linha do `memory.csv`, mais
   uma soma por processo).
2. **Tempo de GPU** por frame com timestamps por lista, cena de gameplay
   fixa e menu excluído.
3. **`write-combined by owner`** (`dddb902`): quanto é nosso e quanto é do
   driver.
4. **Census in-place** por classe: privada inteira, corrida de seção,
   páginas espalhadas; e remaps por segundo por faixa.
5. **Sobreposição física entre shadows vivos** (Shadow × Shadow) contra
   cópia × título.
6. **Draws omitidos por causa**, com as cinco categorias da seção 7 do README.
7. **Bytes lidos pela GPU por frame, por classe de backing**, para a
   decisão PCIe × VRAM.
8. **Decomposição de "lists' steps"** e de "ranges done with".
9. **Envio por submissão**: bytes úteis, pairs, padding, capacidade
   arredondada, primeiros envios inteiros.

**O que invalidaria a arquitetura:**
- (a) se `write-combined by owner` mostrar que os 7 GB são do driver e não
  dependem das nossas alocações, o ganho de memória do zero-copy fica muito
  menor;
- (b) se o census mostrar que a maior parte das cópias é de páginas
  espalhadas e remapeadas com frequência, o zero-copy não se aplica a elas;
- (c) se a GPU passar de 33 ms com a CPU folgada, a meta exige reduzir
  trabalho de GPU.
