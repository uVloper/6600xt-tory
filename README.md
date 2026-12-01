Você será responsável por auxiliar na reestruturação arquitetural do VIctory, trabalhando em conjunto com outra IA responsável pela arquitetura e revisão técnica.

Repositório:
https://github.com/uVloper/6600xt-tory

Branch atual:
perf/list-reuse-fix

**Objetivo principal**

Não queremos continuar apenas com pequenas otimizações, alterações de limites, caches ou variáveis de ambiente. Queremos revisar profundamente a arquitetura do VIctory para eliminar gargalos estruturais de memória e processamento.

**Hardware de referência**

- AMD RX 6600 XT — 8 GB
- Ryzen 5 5500
- 16 GB de RAM
- Windows 11

**Sua primeira missão**

Realize uma auditoria arquitetural completa do código-fonte, especialmente:

- victory-gpu
- victory-hle
- shadow.rs
- inplace.rs
- host.rs
- xmem.rs
- descriptor/
- residency.rs
- pool.rs
- texture.rs
- resource.rs
- list.rs
- behind.rs
- pipeline.rs

Leia também README.md, docs/memory-audit.md, docs/memory-windows.md e os benchmarks disponíveis em diagnostics/.

Investigue:

1. Como a arquitetura representa a memória unificada do Xbox.
2. Por que existem tantas cópias físicas da memória convidada.
3. Como substituir o page pool SEC_RESERVE por uma arquitetura segmentada compatível com heaps D3D12 abertos sobre seções SEC_COMMIT.
4. Como eliminar snapshots e copy-back nos recursos que puderem utilizar zero-copy.
5. Como desacoplar o ciclo de vida dos recursos das referências persistentes dos descritores.
6. Como substituir a sincronização excessiva por um sistema baseado em dependências reais.
7. Como reduzir o número de recursos e alocações individuais do D3D12.
8. Se existe uma arquitetura alternativa mais eficiente do que o atual sistema de shadow buffers.
9. Quais técnicas utilizadas por outros emuladores e translation layers poderiam ser adaptadas ao VIctory.
10. Quais componentes devem ser preservados, refatorados ou substituídos completamente.

Não assuma que todas as decisões arquiteturais existentes são necessárias. Questione-as, mas preserve a semântica do console e a fidelidade gráfica.

**Entregáveis**

- Mapa da arquitetura atual.
- Diagrama das dependências entre subsistemas.
- Identificação dos gargalos estruturais.
- Proposta de nova arquitetura.
- Alternativas com vantagens, desvantagens e riscos.
- Plano de migração incremental.
- Lista de arquivos e funções que deverão ser alterados.
- Estimativa fundamentada do potencial de redução de memória e processamento.
- Estratégia de testes de coerência e compatibilidade.

Registre tudo em docs/architecture-redesign.md.

Nesta primeira etapa, não modifique o código de produção. Precisamos revisar e aprovar conjuntamente a arquitetura antes de implementá-la.

**Restrições**

- Não alterar Windows, pagefile ou hardware.
- Não reduzir resolução ou qualidade gráfica.
- Não descartar comandos gráficos.
- Não utilizar frame generation.
- Não prometer ganhos sem evidências.
- Não repetir experimentos anteriores sem justificativa técnica.

Busque soluções estruturais, mesmo que exijam substituir milhares de linhas de código.
