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
