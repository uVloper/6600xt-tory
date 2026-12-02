# Revisão de arquitetura — V2-19 + V2-20/21 (branch `perf/wc-no-back`)

Revisão do código como está agora: a base V2-19 (outra IA) e os dois portes
do fork AMD que fiz em cima dela (V2-20 WC no-back, V2-21 regiões do section
port). Nada aqui foi compilado nem executado.

## 1. Onde a arquitetura está

O caminho de coerência continua sendo o mesmo da auditoria
(`docs/architecture-redesign.md`): cópias host, refresh por write-watch e
guardas, snapshots, comparação e copy-back. A V2 e os portes acrescentaram
três maneiras de **não** fazer esse ciclo para partes da memória:

| Mecanismo | Memória que sai do ciclo | O que substitui o ciclo |
|---|---|---|
| In-place privado (`VICTORY_INPLACE`) | memória privada comprometida inteira | heap aberto sobre a memória do título |
| Section port + regiões (V2-21) | vistas de seção contíguas (heap gráfico de 32 bits) | heap aberto por uma vista nossa; um placed buffer por região |
| WC no-back (V2-20) | escritas de shader em memória write-combined, cópia na VRAM | a cópia na VRAM fica sendo a dona dos bytes |

As três têm a mesma lacuna estrutural (seção 2, A1): **ninguém avisa as
outras cópias da mesma memória que a GPU escreveu.** Antes, o copy-back
escrevia a memória do título e o landing marcava as páginas
(`watch::landed_beside`), e as outras cópias faziam refresh. Sem copy-back,
esse aviso some.

## 2. Achados

### A1. Visibilidade de escritas da GPU entre cópias (risco de correção) — alto
- **In-place:** `Shadow::gpu_writes` retorna cedo quando `place.is_some()`.
  O próprio comentário diz: "another host copy of the same bytes (a title
  buffer inside this one with a copy of its own, a texture in it) is not
  told: the card's writes are not seen by write watching". A memória do
  título tem os bytes novos, mas o write-watch e as guardas não sabem; uma
  cópia aninhada, uma janela sobre a mesma memória ou a staging de uma
  textura nessa memória ficam com dados velhos.
- **WC no-back:** pior que o in-place, porque a memória do título nem tem
  os bytes novos. Qualquer outra cópia (ou um fill de constantes feito na
  CPU a partir da memória do título) lê dados velhos. O fork AMD aceita
  isso; o invariante é "a CPU não lê WC de volta", mas aqui o problema são
  **outras cópias do host**, não a CPU do título.
- **Como medir antes de corrigir:** contar, no landing, bytes declarados
  como escritos (ou pulados pelo WC no-back) que se sobrepõem a outra cópia
  viva. O `gpu_write_journal` da V2 já resolve faixas para identidade física
  e é o lugar certo para isso.
- **Correção proposta (não implementada):** um "fan-out" de escritas da GPU
  ao fim de cada voo, a partir do journal tornado autoritativo:
  - in-place: abrir as guardas e marcar o journal para a faixa, para que as
    outras cópias e stagings façam refresh da memória do título;
  - WC no-back: cópia GPU→GPU (`CopyBufferRegion`) da cópia dona para as
    outras cópias que mostram a faixa, na próxima submissão, ou invalidar
    essas cópias para que sejam refeitas a partir da dona.

### A2. CPU lendo memória in-place com voos em andamento (V2-21 async) — médio
Com `VICTORY_SECTION_PORT_ASYNC=1`, os passos da CPU na submissão
(`defer_fill`, `defer_constants`, `defer_fill_buffer`, `defer_copy`) podem
ler bytes que uma submissão anterior, ainda na GPU, está escrevendo. O fork
AMD assume que esses passos leem só o que a CPU do título escreveu.
- **Feito agora:** contador `cpu_steps_in_bounds` / `cpu_step_mib` na linha
  `section port lifetime census`. É um limite superior: conta passos cujo
  endereço cai entre o menor e o maior endereço de região, e alguns fills
  são feitos na GPU (`VICTORY_CARD_STEPS=2`).
- **Correção proposta:** para passos cujo endereço está numa região com
  escrita declarada em voo, fazer o passo na GPU (o mecanismo
  `card_steps` já existe para fills) ou esperar só aquele voo.

### A3. Criação de região bloqueada pela pressão da fatia da GPU — corrigido
`section_port::place_for` recusava regiões com `critical_commit()`, que fica
ligado quando a memória compartilhada da GPU passa da linha hard (nos logs
ela fica em ~6,6 de 7,3 GB). A região não acrescenta commit (as páginas já
estão comprometidas) e substitui cópias nessa fatia. Agora usa
`commit_short()`.

### A4. Regiões e janelas in-place nunca são liberadas — baixo/médio
A varredura de janelas ociosas (`shadow::let_go_idle`) usa a contagem de
referências do buffer para saber se algum slot o segura. Com o buffer da
região compartilhado por muitas janelas, a contagem é sempre maior que o
esperado: as janelas in-place nunca saem de `LOOSE`, e a região nunca é
liberada. Uma região pode continuar segurando até 512 MiB de páginas depois
que o título remapeia aquela memória. Correção: contar usuários por região
(um `Arc` por shadow) em vez de inferir pela contagem COM.

### A5. Comparações por fatias de views picked desfazem parte do WC no-back — baixo
`picked.rs` compara, em rodízio, buffers que o heap mostra como UAV e
devolve o que mudou sem ter sido declarado. Faixas que o WC no-back deixou
na GPU podem voltar por esse caminho. Isso só custa tempo; não quebra
coerência.

### A6. Combinações de switches — estrutural
Há dezenas de switches (`VICTORY_*`) e 19 perfis no launcher. Vários já
foram desmentidos nesta máquina (GPURO, Windows BAR, grid fino sem sticky).
Cada um mantém caminho de código e multiplica combinações não testadas.
Recomendo, depois da próxima rodada de medidas: transformar em padrão o que
for comprovado, apagar o que falhou e deixar o launcher com 3–4 perfis.

### A7. Pendências estruturais herdadas da V2 (registradas nos stage docs)
- Reexecução de listas: `State::tables_done` pode devolver slots dinâmicos
  antes de uma ressubmissão (stage 4 e 9). Precisa de gravação imutável por
  geração (V2-24 no plano).
- Journal de escritas da GPU é observacional (stage 3). Tornar autoritativo
  é pré-requisito para A1, A2 e para remover snapshots de forma ampla.
- Draws descartados por pipeline ausente (até ~5.000/frame) invalidam
  comparação de FPS.

## 3. Ordem recomendada

1. **Medir** com o build atual: V2-18 combined, V2-20, V2-21; ler
   `section port lifetime census` (regiões, `region_hits`, `cpu_steps`), a
   linha do WC no-back e procurar artefatos.
2. **A1, medição:** contador de sobreposição entre escritas da GPU sem
   copy-back e outras cópias vivas (journal).
3. **A1, correção:** fan-out de escritas da GPU, primeiro para in-place
   (abrir guardas e marcar journal), depois para WC no-back.
4. **A2:** passos da CPU sobre regiões com escrita em voo vão para a GPU.
5. **A4:** contagem de usuários por região.
6. **A6:** consolidar switches e perfis.

## 4. Mudanças feitas nesta revisão

- `inplace/section_port.rs`: região usa `commit_short()` (A3); contador
  `cpu_steps_in_bounds` / `cpu_step_mib` (A2), com limites de endereço
  atômicos para não travar os caminhos quentes.
- `host.rs`: `defer_copy`, `defer_fill`, `defer_constants` e
  `defer_fill_buffer` alimentam o contador.
- `inplace.rs`: `section_cpu_step`.

## 5. A1 implementado (V2-22)

### In-place (privado e section port)
- `Shadow::gpu_writes` de uma cópia in-place agora registra a faixa na lista
  (`HostList::defer_in_place_written`); as views picked in-place também.
- Quando a lista termina (`read_backs`, chamado nos três caminhos de
  conclusão), `note_in_place_writes` junta as faixas e chama
  `watch::landed_beside(páginas, faixas)`: o mesmo aviso que o landing dá
  depois de um copy-back. O journal marca as páginas, inclusive em outras
  vistas das mesmas páginas, e texturas posicionadas ali são refeitas. As
  outras cópias releem essas páginas no próximo refresh.
- Contador: `coherence between host copies since the start: in-place
  writes noted`.

### WC no-back
- **Exclusividade:** uma faixa só fica na GPU se nenhuma outra cópia do host
  segura a mesma memória agora (`Shadow::wc_exclusive` →
  `shadow::others_overlap`: cópias de buffers, janelas, cópias exatas e
  stagings de textura).
- **Registro de donos** (`wc::own`): toda faixa deixada na GPU é anotada com
  a cópia dona.
- **Revogação** (`wc::claim`): antes de ler a memória do título sobre uma
  faixa anotada, todo consumidor do host revoga a posse. São eles: criação
  de cópia de buffer, de janela, de cópia exata, de cópia in-place, de
  staging de textura, detile de textura, e fills/cópias da CPU na
  submissão. O dono passa a fazer copy-back normal para sempre.
- **Flush:** as faixas revogadas entram como escritas declaradas na próxima
  submissão (`wc::take_flush` em `Host::submit`). A comparação por hash na
  GPU acha as peças que os shaders mudaram desde o último envio e o landing
  as põe na memória do título.
- **Limites conhecidos:**
  - a primeira leitura do consumidor que revogou ainda pode ver bytes
    antigos, porque vem antes do flush. Contado em `claims before the flush
    landed`;
  - se a CPU subiu dados para uma peça depois da escrita da GPU, o hash
    daquela peça foi refeito e a escrita da GPU não é achada pela
    comparação;
  - cópias de buffers são procuradas entre as 512 que começam abaixo do fim
    da faixa.
- Linha de log: `write-combined coherence (VICTORY_WC_NO_BACK)`. Se
  `owners revoked` ficar em 0 numa execução, nenhum consumidor tocou a
  memória deixada na GPU, e os limites acima não ocorreram.
