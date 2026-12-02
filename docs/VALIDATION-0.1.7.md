# Sumi 0.1.7 — validação do workspace

## Desktop, sem janela

O ponto de partida foi `d78f7ae`, com a fundação Android já integrada. A captura de referência abriu o documento real `crates/core/tests/fixtures/sumi-0.1.3.sumi` e renderizou `Interface::show`, canvas e egui no mesmo alvo wgpu fora da tela.

| Antes | Depois | Por quê |
| --- | --- | --- |
| Pintar, Borrar e Borracha apareciam no topo e na lateral. Em janelas sem rail, ferramentas extras desapareciam. | Ferramentas de pintura no topo; ferramentas extras no Tool Rail ou no menu **More tools**. | Mantém o acesso mesmo com janela estreita ou com dois docks. |
| O balde cobria a navegação e mantinha o destaque e os sliders do pincel. | Parâmetros abaixo das abas, em uma ou duas linhas. Desfazer/refazer ficam ao alcance; o dock de pincéis, se escolhido, continua disponível. | Trocar de documento e preencher são ações independentes. |
| O Studio Dock reservava até 320 pontos ao seletor de cor. | Divisor redimensionável; aba, tamanho e expansão persistidos; disco compacto com cores recentes. | Dá mais espaço às camadas sem tirar o seletor da mesma região. |
| A barra de status podia sobrepor os controles de zoom em espaço reduzido. | O resumo é truncado antes dos controles; o texto completo aparece ao passar o ponteiro. | Fit e zoom continuam utilizáveis com o dock e em HiDPI. |

Na referência de 1280×800, a região escura inferior era a margem quadriculada do canvas ajustado à janela, seguida da barra de status de 26 pontos. Não se reproduziu uma faixa preta separada no frame wgpu. A apresentação pelo compositor da janela exige uma verificação distinta.

### Reprodução

```sh
cargo test --locked -j 1 -p sumi-desktop workspace_compact_tools -- --test-threads=1
SUMI_WORKSPACE_CAPTURES=/tmp/sumi-workspace cargo test --locked -j 1 \
  -p sumi-desktop workspace_headless_capture -- --ignored --test-threads=1
```

O primeiro teste clica no menu compacto, entra no balde, troca para outra aba enquanto o balde está ativo e sai pelo botão **Done**. O segundo renderiza pincel e balde a 1280×800 (Inkstone), 900×700 pontos a 1,5× (Washi, controles no lado oposto) e 640×480 pontos a 1,5× (compacto). A captura verifica as dimensões do contexto do balde, evita sobreposição com as abas e falha se a GPU não renderizar.

## Gates que exigem outra validação

- A captura não passa pelo compositor do sistema ou pela fila de eventos nativos. Ficam em aberto a avaliação com artistas, caneta física, acessibilidade assistiva e a medição de latência de entrada.
- O [ADR Android](ADR-0.1.7-android.md) descreve o que o runtime aceita. A Activity, a superfície nativa e a validação num Android ARM64 físico ainda são necessárias.
- A [baseline 0.1.4](BASELINE-0.1.4.md) e os [números 0.1.6](AUDIT-0.1.6-COMPOSITOR-FILTERS.md) cobrem a engine; faltam medições comparáveis de filtros/camadas de ajuste e sessões prolongadas para 0.1.7.
- A versão do workspace e o changelog estão preparados. Os pacotes de distribuição e a autorização de publicação ainda são gates separados.
