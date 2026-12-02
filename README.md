# VIctory V3 — Proposta de reformulação arquitetural e revisão técnica independente

## 1. Seu papel nesta discussão

Atue como um engenheiro de software sênior especializado em:

- Arquitetura de emuladores e camadas de compatibilidade.
- Direct3D 12 e Vulkan.
- Gerenciamento de memória virtual e física.
- Arquitetura de GPUs AMD RDNA 2.
- Tradução de shaders e comandos gráficos.
- Engenharia de desempenho.
- Sincronização e coerência entre CPU e GPU.
- Desenvolvimento de sistemas de baixo nível em Rust e C++.

Esta proposta foi desenvolvida em conjunto com outra IA. Sua função não é simplesmente concordar com ela.

Quero uma revisão técnica independente, rigorosa, criteriosa e fundamentada. Questione todas as premissas relevantes, identifique erros conceituais, proponha alternativas e considere inclusive arquiteturas radicalmente diferentes.

Não seja otimista por conveniência. Não invente benchmarks, capacidades de hardware ou estimativas de desempenho sem fundamentação.

Sua resposta será enviada à IA responsável pela proposta original para que possamos debater e construir uma arquitetura consensual.

---

# 2. Contexto do projeto

O VIctory é uma camada experimental de compatibilidade para executar aplicações Xbox Series em computadores Windows, utilizando um backend Direct3D 12.

Repositório atualmente utilizado:

https://github.com/uVloper/6600xt-tory

A versão pública pode estar desatualizada em relação ao working tree local, que contém modificações arquiteturais adicionais.

O projeto é predominantemente desenvolvido em Rust.

Nosso objetivo é executar o GTA VI com estabilidade, integridade gráfica e desempenho aceitável em um computador intermediário.

## Hardware de referência

- CPU: AMD Ryzen 5 5500, 6 núcleos e 12 threads.
- GPU: AMD Radeon RX 6600 XT, 8 GB de VRAM.
- RAM: 16 GB.
- Sistema: Windows 11.
- Armazenamento SSD.
- Backend gráfico atual: Direct3D 12.

A GPU reportou TiledResourcesTier=4 durante uma consulta ao dispositivo.

A arquitetura deve ser desenvolvida especificamente considerando essa configuração, e não computadores com 32 ou 64 GB de RAM.

## Objetivos finais

- 30 FPS estáveis em gameplay real.
- Integridade gráfica.
- Ausência de crashes por memória.
- Compatibilidade com 16 GB de RAM.
- Utilização eficiente dos 8 GB de VRAM.
- Não depender de frame generation.
- Não exigir alterações no Windows, pagefile, TDR ou hardware.

Reduções opcionais de qualidade gráfica são aceitáveis em perfis específicos, mas não devem mascarar problemas de eficiência da arquitetura.

---

# 3. Situação atual

Versões anteriores conseguiram chegar ao gameplay, porém com desempenho extremamente baixo.

Resultados observados em diferentes execuções:

- Aproximadamente 1,4 FPS em uma das execuções mais pesadas.
- Entre 3 e 9 FPS em alguns testes anteriores.
- FPS superiores em telas leves de carregamento, que não representam gameplay.
- Crashes por insuficiência de memória.
- Erros DXGI_ERROR_DEVICE_REMOVED e DEVICE_HUNG.
- Tela preta temporária no monitor inteiro seguida de encerramento.
- Picos elevados de memória privada e commit do sistema.

As execuções não são benchmarks perfeitamente equivalentes. Portanto, não trate essas diferenças como comparações controladas.

## Últimas medições de memória

Com o VIctory fechado:

- Commit total: 26,57 GiB.
- Limite de commit: 39,89 GiB.
- RAM física disponível: 5,98 GiB.
- Memória privada somada de todos os processos: 19,39 GiB.
- Pool paginado do kernel: 0,99 GiB.
- Pool não paginado: 1,11 GiB.

Durante uma execução recente:

- Memória privada do VIctory: aproximadamente 12,17 GiB.
- Commit total: aproximadamente 39,88 GiB.
- Encerramento após aproximadamente 72 segundos.
- Falha de alocação E_OUTOFMEMORY.
- Código de encerramento 0x887A0005.

Não confunda commit, working set, memória privada, espaço virtual de GPU e residência física.

A diferença de commit antes e durante a execução também não deve ser automaticamente atribuída exclusivamente à memória privada do VIctory.

## Último crash

Uma solicitação de upload de 429.719.552 bytes, aproximadamente 410 MiB, falhou.

Caminho identificado:

queue::execute
→ queue::submit_cut
→ queue::release_held
→ Host::submit
→ host::send::take
→ Host::upload_buffer

A recuperação de memória ociosa foi executada, mas não conseguiu liberar capacidade suficiente.

Outras execuções também apresentaram falhas de criação de:

- Shared buffers.
- Texturas.
- Upload buffers.
- Descriptor heaps.
- Compilação de shaders.

Isso indica pressão global de memória, mas ainda não temos atribuição quantitativa completa de todas as categorias responsáveis.

---

# 4. Arquitetura existente e intervenções anteriores

O VIctory possui mecanismos que representam a memória do console em recursos host, incluindo estruturas chamadas Shadows.

Uma mesma região pode possuir simultaneamente:

- Memória original do título.
- Shadows independentes.
- Buffers de staging.
- Recursos residentes na GPU.
- Snapshots.
- Representações necessárias para submissões em voo.

Nem todas essas representações são redundantes. Algumas são necessárias para conversão, coerência, preservação de versões ou compatibilidade gráfica.

As intervenções anteriores incluíram:

- Compartilhamento físico de memória baseada em Windows sections.
- Identificação de intervalos físicos.
- Registro de aliases e gerações.
- Tentativas de compartilhamento de intervalos menores.
- Resolução segmentada.
- Pools de staging.
- Reutilização de capacidade de upload entre subsistemas.
- Redução do arredondamento das alocações.
- Recuperação de memória ociosa.
- Retirement baseado em conclusão de trabalho.
- Instrumentação de memória.

## Resultados importantes

Em uma execução:

- 2.178 tentativas de compartilhamento físico.
- 2.165 falhas de resolução.
- 2.072 falhas classificadas como lacunas.
- 93 offsets descontínuos.
- 10 regiões abertas.
- 31 MiB compartilhados.
- Três tentativas de intervalos estreitos, nenhuma bem-sucedida.

A classificação posterior das lacunas mostrou que aproximadamente 42% dos bytes amostrados correspondiam a memória privada comprometida.

Isso significa que ausência de registro físico não equivale necessariamente a memória inválida.

Em outra execução:

- 1.737 empréstimos do pool de staging.
- Aproximadamente 14,52 MiB acumulados emprestados.
- Redução da capacidade de staging de 704 para 192 MiB.
- Crescimento da memória privada de aproximadamente 4,29 GiB em 14 segundos.

Após retirement mais preciso:

- Aproximadamente 35 mil peças de staging devolvidas.
- Cerca de 1,78 GiB acumulados devolvidos ao pool.
- Nenhuma capacidade registrada aguardando retirement nas amostras.
- Capacidade máxima de staging de 320 MiB.
- Capacidade final de staging de 64 MiB.

Apesar dessas melhorias locais, o consumo global continua crítico e a estabilidade piorou em relação a algumas versões anteriores.

Não consideramos essas otimizações um sucesso global de desempenho.

---

# 5. Proposta arquitetural V3 — Memory First

A proposta atual é preservar a compatibilidade já conquistada e reconstruir os subsistemas de memória e execução por baixo dela.

Não queremos simplesmente adicionar novos caches, registries e mecanismos sobre estruturas já existentes.

Queremos substituir mecanismos ineficientes.

## 5.1. Virtual Memory Manager

Responsável por:

- Endereços virtuais do título.
- Identidade física quando conhecida.
- Gerações de mapeamento.
- Aliases.
- Resolução por intervalos.
- Invalidação após remapeamento.

A identidade física deve ser independente da geração do mapeamento virtual e da identidade do recurso D3D12.

Não desejamos realizar buscas globais por página em cada draw.

## 5.2. Shared Backing

Utilizar compartilhamento direto da memória original quando:

- A região for efetivamente compartilhável.
- O intervalo cumprir os requisitos de contiguidade.
- O heap e recurso D3D12 forem compatíveis.
- Coerência e lifetime estiverem garantidos.

Não assumir que qualquer memória privada possa ser importada diretamente.

## 5.3. Canonical Copied Backing

Para memória que exige cópia, criar uma representação host canônica compartilhada por consumidores compatíveis.

A ideia é evitar múltiplas Shadows independentes contendo os mesmos dados.

Separar:

- Identidade dos dados.
- Backing proprietário do recurso.
- View lógica.
- Offset.
- Comprimento.
- Geração.
- Versão do conteúdo.
- Estado de coerência.
- Dependências em voo.

Começar com consumidores delimitados:

- Vertex buffers.
- Index buffers.
- Argumentos de execução indireta.
- Indirect count buffers.

Avaliar posteriormente descritores persistentes, root views, texturas e recursos graváveis.

Considerar arenas convencionais ou reserved buffers com tile mappings.

A implementação deverá substituir alocações reais, não apenas criar abstrações adicionais.

## 5.4. Coherence Manager

Centralizar o rastreamento de validade e autoridade por intervalos.

Distinguir:

- Conteúdo atualizado na CPU.
- Conteúdo atualizado na GPU.
- Conteúdo sincronizado.
- Intervalos modificados.
- Versões ainda utilizadas por submissões anteriores.
- Views invalidadas por remapeamento.

Objetivos:

- Evitar verificações redundantes.
- Evitar cópias integrais quando somente pequenos intervalos mudaram.
- Reduzir snapshots.
- Preservar a ordem das operações.
- Evitar corrupção gráfica.

Não assumir que escritas da CPU possam ser interceptadas perfeitamente sem custo ou limitações.

## 5.5. Upload Scheduler

Substituir preparação monolítica de centenas de MiB por streaming incremental quando semanticamente possível.

Utilizar:

- Arenas reutilizáveis.
- Ring buffers.
- Subalocação.
- Retirement por fences.
- Controle de crescimento.
- Eliminação de intervalos redundantes.
- Agrupamento de transferências.

Dividir uma alocação em vários buffers simultaneamente ativos não constitui redução efetiva de memória.

Precisamos encontrar fronteiras seguras de submissão e reduzir o pico simultâneo de dados.

## 5.6. Resource Allocator

Utilizar pools organizados por propriedades de memória e compatibilidade:

- DEFAULT buffers.
- DEFAULT textures.
- UPLOAD.
- READBACK.
- Recursos transitórios.
- Descritores.

Avaliar placed resources, subalocação de heaps, alinhamento, fragmentação e reaproveitamento.

Considerar D3D12 Memory Allocator ou implementação equivalente adaptada ao Rust.

Não presumir que subalocação elimine duplicação de conteúdo.

## 5.7. Budget and Residency Controller

Controlar separadamente:

- Commit do sistema.
- Memória privada.
- Working set.
- Orçamento LOCAL da GPU.
- Orçamento NON_LOCAL.
- Recursos ativos.
- Recursos ociosos.
- Recursos em voo.
- Recursos reconstruíveis.

Implementar backpressure antes da exaustão da memória.

Aguardar apenas trabalho efetivamente submetido que possa liberar recursos.

Nunca aguardar fences de submissões que ainda dependem da própria alocação.

Evitar deadlocks e starvation.

Se não existir possibilidade segura de progresso, encerrar controladamente, sem saturar completamente o sistema.

Não utilizar limites arbitrários para descartar comandos gráficos válidos.

## 5.8. Sparse Memory

Investigar reserved buffers e tiled resources para representar grandes espaços virtuais com memória comprometida sob demanda.

O modelo é inspirado no Xenia.

Sabemos que:

- O Xenia controla a memória física emulada.
- O VIctory não possui necessariamente o mesmo controle.
- O modelo do Xenia ainda realiza cópias.
- Reserved resources não transformam automaticamente memória privada em backing importável.
- O suporte do dispositivo não garante viabilidade de todas as operações desejadas.

Avalie criticamente se memória esparsa é realmente a melhor opção ou se arenas convencionais seriam superiores.

## 5.9. Command Translation and Caching

Reduzir o trabalho repetido de preparação gráfica.

Investigar:

- Representação intermediária de comandos.
- Cache de tradução.
- Reutilização de resolução de recursos.
- Cache de estados gráficos.
- Cache e reciclagem de descritores.
- Eliminação de chamadas redundantes.
- Agrupamento de barreiras.
- Reutilização de command lists quando seguro.
- Preparação paralela.

Endereços, gerações, estados e dependências dinâmicas precisam ser respeitados.

## 5.10. Shader Pre-Compilation

Investigar pré-compilação de shaders e pipelines.

Proposta:

- Identificar shaders e PSOs utilizados.
- Separar tradução de shader e compilação de pipeline.
- Manter cache persistente no SSD.
- Carregar resultados sob demanda.
- Limitar concorrência de compilação.
- Evitar pré-carregar tudo na RAM.
- Invalidar caches incompatíveis com GPU, driver ou versão da tradução.
- Reduzir compilações durante gameplay.

O VIctory já possui mecanismos de pipeline cache. A proposta é revisar, aproveitar e melhorar o sistema existente.

## 5.11. Texture Streaming

Investigar:

- Residência de mipmaps sob demanda.
- Tiled textures.
- Sampler Feedback, se suportado e adequado.
- Eviction de dados reconstruíveis.
- Reutilização de staging.
- Redução de conversões redundantes.
- Preservação de formatos comprimidos quando possível.

Separar streaming sem perda intencional de qualidade de opções que efetivamente reduzam a qualidade máxima das texturas.

## 5.12. Resolution Management

Avaliar controle real da resolução interna.

Possíveis perfis:

- Original.
- 900p.
- 720p.
- 540p experimental.

Não confundir resolução interna com resolução da janela.

Precisamos considerar:

- Render targets.
- Depth buffers.
- Viewports.
- Scissor rectangles.
- Constantes de shaders.
- Recursos temporais.
- Coordenadas de amostragem.
- Históricos de pós-processamento.

Avaliar se a camada de compatibilidade possui informação suficiente para alterar essas dimensões corretamente.

## 5.13. Upscaling

Avaliar FSR como recurso posterior e opcional.

Não assumir que upscaling resolverá gargalos de CPU.

Considerar custo de integração, buffers necessários, memória adicional e integridade gráfica.

Frame generation não faz parte da meta de 30 FPS reais.

---

# 6. Orçamento de memória proposto

Metas preliminares, sujeitas à revisão:

- Memória privada do VIctory: 6–8 GiB.
- Utilização de VRAM: aproximadamente 5–6,5 GiB, condicionada ao orçamento real do dispositivo.
- Margem de commit do sistema: preferencialmente superior a 4 GiB.
- Uploads transitórios: 128–256 MiB inicialmente.
- Readback transitório: 64–128 MiB inicialmente.
- Snapshots: somente quando indispensáveis.

Esses valores ainda não foram validados.

Precisamos descobrir o piso mínimo de memória original do título e os requisitos reais de recursos simultaneamente ativos.

Não trate esses objetivos como limites rígidos capazes de garantir funcionamento.

Questione se são realistas e proponha um orçamento melhor fundamentado.

---

# 7. Referências arquiteturais estudadas

Utilize estas referências e procure outras quando necessário.

## Xenia

https://github.com/xenia-project/xenia

Investigar:

- SharedMemory.
- D3D12 shared memory.
- Validity tracking.
- Cache de texturas.
- Processamento gráfico.
- Upload buffer pools.
- Pipeline cache.

## AMD D3D12 Memory Allocator

https://github.com/GPUOpen-LibrariesAndSDKs/D3D12MemoryAllocator

Investigar:

- Suballocation.
- Linear allocators.
- Virtual allocator.
- Heap management.
- Fragmentation.
- Aliasing.

## DXVK

https://github.com/doitsujin/dxvk

Investigar gerenciamento de memória, pipelines e tradução eficiente.

## VKD3D-Proton

https://github.com/ValveSoftware/vkd3d-proton

Investigar tradução gráfica, heaps, sincronização e descritores.

## RPCS3

https://github.com/RPCS3/rpcs3

Investigar caches gráficos, recursos transitórios e processamento de comandos.

## Microsoft

https://learn.microsoft.com/en-us/windows/win32/direct3d12/fence-based-resource-management

Investigar fences, residência, reserved resources, enhanced barriers, pipeline libraries e command lists.

## AMD GPUOpen

https://gpuopen.com/learn/rdna-performance-guide/

Investigar recomendações específicas para a arquitetura RDNA.

Não limite sua investigação a essas referências. Procure papers, documentação técnica, projetos open source e implementações alternativas.

Respeite as licenças de software.

---

# 8. Perguntas obrigatórias para a revisão

Responda criteriosamente a todas.

1. A arquitetura proposta possui fundamentos corretos?

2. Quais premissas estão erradas, incompletas ou excessivamente otimistas?

3. Qual é o piso teórico e prático de memória necessário para essa camada de compatibilidade?

4. É razoável tentar executar esse workload com 16 GB de RAM e 8 GB de VRAM?

5. A arquitetura de backing canônico realmente reduziria o consumo ou poderia apenas deslocar o problema?

6. Existe uma arquitetura superior à proposta híbrida?

7. Devemos utilizar reserved buffers, arenas convencionais ou outra representação?

8. Como garantir coerência CPU/GPU sem realizar cópias e verificações excessivas?

9. Como tratar páginas privadas, regiões descontínuas, aliases e remapeamentos?

10. Como eliminar a alocação monolítica de aproximadamente 410 MiB sem violar dependências gráficas?

11. Como impedir crescimento descontrolado de recursos indispensáveis simultaneamente ativos?

12. A pré-compilação de shaders ajudaria significativamente nesse caso?

13. Qual seria a estratégia mais eficiente de cache persistente?

14. A redução da resolução interna seria tecnicamente viável dentro da camada de compatibilidade?

15. Texture streaming poderia produzir ganhos maiores que resolução reduzida?

16. Existem mecanismos de compressão, compactação, eviction ou reconstrução de recursos que deveriam ser considerados?

17. Seria vantajoso reconsiderar completamente o backend D3D12 e utilizar Vulkan? Justifique o custo e os benefícios.

18. Quais oportunidades importantes não foram consideradas na proposta?

19. Qual subsistema apresenta maior potencial de redução de frame time?

20. Qual seria a ordem correta de implementação?

21. Quais alterações anteriores deveriam ser mantidas, substituídas ou revertidas?

22. Quais riscos de corrupção gráfica, deadlock, race condition ou regressão de desempenho existem?

23. Quais testes e ferramentas de profiling são indispensáveis?

24. Quais evidências ainda faltam para avaliar a viabilidade de atingir 30 FPS?

25. Se você tivesse liberdade para redesenhar completamente a arquitetura, o que faria de diferente?

---

# 9. Formato obrigatório da resposta

Organize sua análise nas seguintes seções.

## A. Parecer executivo

Apresente sua avaliação geral e identifique os principais problemas da proposta.

## B. Crítica arquitetural

Analise cada subsistema.

Classifique as propostas como:

- Aprovar.
- Aprovar com modificações.
- Rejeitar.
- Evidência insuficiente.

Explique tecnicamente cada decisão.

## C. Arquitetura alternativa

Apresente sua própria arquitetura.

Inclua:

- Componentes.
- Responsabilidades.
- Fluxo de dados.
- Ownership.
- Coerência.
- Lifetime.
- Sincronização.
- Gerenciamento de recursos.
- Tratamento de pressão de memória.

Utilize diagramas quando ajudarem.

## D. Orçamento de memória

Proponha uma distribuição de memória considerando 16 GB de RAM e 8 GB de VRAM.

Diferencie valores medidos, metas propostas e hipóteses.

Identifique o piso de memória que ainda precisa ser medido.

## E. Orçamento de desempenho

Considere 33,3 ms por frame para 30 FPS.

Analise CPU, GPU, sincronização, memória, tradução, shaders e operações auxiliares.

Não some tempos que possam ocorrer simultaneamente.

## F. Matriz de prioridades

Para cada intervenção, informe:

- Impacto potencial.
- Evidência disponível.
- Complexidade.
- Risco.
- Dependências.
- Como validar.
- Critério de aceitação.
- Condição de rollback.

## G. Roadmap de implementação

Apresente etapas ordenadas que possam ser entregues ao Codex.

Cada etapa deve possuir resultado funcional e mensurável.

Evite um roadmap composto apenas de instrumentação e documentação.

## H. Decisões que você contestaria

Liste as decisões da proposta original que você considera incorretas ou perigosas.

Apresente argumentos técnicos que possam ser utilizados em um debate com a outra IA.

## I. Pesquisa complementar

Apresente referências verificáveis.

Quando possível, indique arquivos, funções, algoritmos e implementações específicas.

## J. Veredito final

Responda:

- Qual arquitetura você adotaria?
- O que implementaria primeiro?
- O que evitaria completamente?
- O objetivo de 30 FPS parece tecnicamente plausível?
- O que precisaria ser demonstrado antes de estabelecer uma previsão?

---

# 10. Regras de rigor

Não concorde automaticamente com a proposta.

Não confunda alocação virtual com memória residente.

Não confunda capacidade reciclável com memória devolvida ao sistema.

Não confunda reutilização de recursos com eliminação de cópias.

Não atribua todo o commit do Windows ao VIctory.

Não considere testes unitários aprovados como prova de ganho em gameplay.

Não considere FPS em telas leves como desempenho real.

Não proponha descartar operações gráficas válidas.

Não prometa ganhos sem benchmark.

Não apresente percentuais de confiança arbitrários como evidência científica.

Não recomende simplesmente aumentar RAM ou pagefile.

Não presuma que toda memória seja diretamente importável.

Não presuma que reduzir resolução resolva gargalos de CPU.

Não recomende uma reescrita completa sem avaliar o custo de perder a compatibilidade existente.

Diferencie claramente:

- Fatos verificados.
- Inferências técnicas.
- Hipóteses.
- Propostas.
- Riscos.
- Informações ainda desconhecidas.

Se você não tiver acesso ao working tree atualizado, declare essa limitação.

Quero a análise mais criteriosa possível, mesmo que ela contradiga completamente a proposta inicial.

Nosso objetivo é construir a melhor arquitetura tecnicamente possível para o VIctory dentro das limitações desse hardware, e não defender as decisões tomadas anteriormente.
